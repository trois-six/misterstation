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

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::core::image_io;
use crate::core::math;
use crate::core::renderer::{self, TextureRef, TextureType};
use crate::core::resources::resource_manager;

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
/// raster cache ([`svg_cache`]).
#[derive(Debug)]
enum RamPixels {
    Owned(Vec<u8>),
    Shared(Arc<SvgRaster>),
}

impl RamPixels {
    fn as_slice(&self) -> &[u8] {
        match self {
            RamPixels::Owned(pixels) => pixels,
            RamPixels::Shared(raster) => &raster.pixels,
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

        // Rasterize without holding the lock (ES holds it, which stalls the
        // main thread's loadStatus() calls for the whole rasterization).
        let Some(svg) = rasterize_svg(file_data, source_height) else {
            log::error!("Error parsing SVG image.");
            return false;
        };

        let sizes = SvgSizes::of(&svg);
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
        inner.data_rgba = Some(pixels);
    }

    /// `load()`'s SVG branch, with the resident raster cache: a built-in
    /// resource SVG (`:/...`) already rasterized at this height is taken
    /// from [`svg_cache`] without reading or parsing the file again; any
    /// other SVG is read and rasterized as ES does (`initSVGFromMemory`).
    fn load_svg(&self, path: &str) -> bool {
        if !svg_cache::is_cacheable_path(path) {
            let data = resource_manager::get_file_data(path);
            return self.init_svg_from_memory(data.as_slice());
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
                let Some(svg) = rasterize_svg(data.as_slice(), source_height) else {
                    log::error!("Error parsing SVG image.");
                    return false;
                };
                let raster = Arc::new(svg);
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

        self.init_from_rgba_vec(image_rgba, width, height)
    }

    /// `initFromRGBA`, taking ownership of the pixels (ES copies them).
    pub fn init_from_rgba_vec(&self, data_rgba: Vec<u8>, width: usize, height: usize) -> bool {
        // If already initialised then don't read again
        let mut inner = self.lock();
        if inner.data_rgba.is_some() || inner.uploaded {
            return true;
        }

        inner.data_rgba = Some(RamPixels::Owned(data_rgba));
        inner.width = width;
        inner.height = height;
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
                retval = self.init_image_from_memory(data.as_slice());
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
}

/// `class TextureData`.
#[derive(Debug)]
pub struct TextureData {
    tile: bool,
    shared: Arc<TextureDataShared>,
    /// `mTextureID`.
    texture: RefCell<Option<TextureRef>>,
    bind_generation: Cell<u64>,
}

impl TextureData {
    /// `TextureData(bool tile)`.
    pub fn new(tile: bool) -> Self {
        TextureData {
            tile,
            shared: Arc::new(TextureDataShared::default()),
            texture: RefCell::new(None),
            bind_generation: Cell::new(0),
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

    /// `initSVGFromMemory`.
    pub fn init_svg_from_memory(&self, file_data: &[u8]) -> bool {
        self.shared.init_svg_from_memory(file_data)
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
        let Some(data) = inner.data_rgba.as_ref().map(RamPixels::as_slice) else {
            return false;
        };
        // Make sure we're ready to upload
        if inner.width == 0 || inner.height == 0 {
            return false;
        }

        // Upload texture
        let texture = renderer::create_texture(
            TextureType::Rgba,
            true,
            self.tile,
            inner.width as u32,
            inner.height as u32,
            Some(data),
        );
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
    pub fn get_vram_usage(&self) -> usize {
        let inner = self.shared.lock();
        if inner.uploaded || inner.data_rgba.is_some() {
            inner.width * inner.height * 4
        } else {
            0
        }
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
}

/// An SVG rasterized the way `initSVGFromMemory` does with nanosvg.
#[derive(Debug)]
pub(crate) struct SvgRaster {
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
    pub(crate) const MAX_BYTES: usize = 256 * 1024;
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

/// Parses `file_data` at 96 DPI and rasterizes it at `source_height` (the
/// SVG's own height when 0), keeping the aspect ratio, into straight-alpha
/// RGBA rows bottom-up. `None` when the SVG can't be parsed or has no size.
pub(crate) fn rasterize_svg(file_data: &[u8], source_height: f32) -> Option<SvgRaster> {
    let options = resvg::usvg::Options {
        dpi: DPI,
        ..resvg::usvg::Options::default()
    };
    let tree = resvg::usvg::Tree::from_data(file_data, &options).ok()?;
    let svg_width = tree.size().width();
    let svg_height = tree.size().height();
    if svg_width == 0.0 || svg_height == 0.0 {
        return None;
    }

    let source_height = if source_height == 0.0 {
        svg_height
    } else {
        source_height
    };

    let source_width = (source_height * svg_width) / svg_height;

    let width = math::round(source_width) as usize;
    let height = math::round(source_height) as usize;

    // ES bug fixed: ES allocates `mWidth * mHeight * 4` bytes whatever the
    // size, so a huge `width`/`height` (or source size) overflowed the
    // multiplication or exhausted the memory. Such an SVG is rejected like
    // an unparsable one.
    let pixel_count = width
        .checked_mul(height)
        .filter(|&count| count <= MAX_SVG_PIXELS)?;

    let mut pixels = vec![0u8; pixel_count * 4];

    let scale = (height as f32 / svg_height).min(width as f32 / svg_width);
    if let Some(mut pixmap) =
        resvg::tiny_skia::PixmapMut::from_bytes(&mut pixels, width as u32, height as u32)
    {
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap,
        );
    }
    unpremultiply_alpha(&mut pixels, width, height);

    image_io::flip_pixels_vert(&mut pixels, width, height);

    Some(SvgRaster {
        pixels,
        width,
        height,
        source_width,
        source_height,
    })
}

/// nanosvg's `nsvg__unpremultiplyAlpha`: straight alpha, then transparent
/// pixels take the average color of their opaque neighbours ("defringe") so
/// linear filtering doesn't darken the edges.
///
/// nanosvg quirk kept: the left and top neighbours are only looked at from
/// `x > 1` / `y > 1` (`x-1 > 0`).
// Same integer math as nanosvg, written the same way.
#[allow(clippy::manual_checked_ops)]
fn unpremultiply_alpha(image: &mut [u8], w: usize, h: usize) {
    let stride = w * 4;

    // Unpremultiply
    for px in image.chunks_exact_mut(4) {
        let a = u32::from(px[3]);
        if a != 0 {
            px[0] = (u32::from(px[0]) * 255 / a) as u8;
            px[1] = (u32::from(px[1]) * 255 / a) as u8;
            px[2] = (u32::from(px[2]) * 255 / a) as u8;
        }
    }

    // Defringe
    for y in 0..h {
        for x in 0..w {
            let i = y * stride + x * 4;
            if image[i + 3] != 0 {
                continue;
            }
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut add = |j: usize| {
                r += u32::from(image[j]);
                g += u32::from(image[j + 1]);
                b += u32::from(image[j + 2]);
                n += 1;
            };
            if x > 1 && image[i - 1] != 0 {
                add(i - 4);
            }
            if x + 1 < w && image[i + 7] != 0 {
                add(i + 4);
            }
            if y > 1 && image[i - stride + 3] != 0 {
                add(i - stride);
            }
            if y + 1 < h && image[i + stride + 3] != 0 {
                add(i + stride);
            }
            if n > 0 {
                image[i] = (r / n) as u8;
                image[i + 1] = (g / n) as u8;
                image[i + 2] = (b / n) as u8;
            }
        }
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
        // a missing resource fails as before and is not cached
        let t = TextureData::new(false);
        t.init_from_path(":/does_not_exist.svg");
        assert!(!t.load());
        assert_eq!(t.load_status(), LoadStatus::Failed);
        assert_eq!(svg_cache::len(), 0);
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
        // 64x64 rasters (16 KiB): 16 fit in 256 KiB
        for i in 0..40 {
            svg_cache::insert(&format!(":/{i}.svg"), 0.0, &raster(64));
            assert!(svg_cache::mem_usage() <= svg_cache::MAX_BYTES);
            // the first one stays: it is used again every time
            assert!(svg_cache::get(":/0.svg", 0.0).is_some());
        }
        assert_eq!(svg_cache::len(), svg_cache::MAX_BYTES / (64 * 64 * 4));
        assert!(svg_cache::get(":/1.svg", 0.0).is_none());
        assert!(svg_cache::get(":/39.svg", 0.0).is_some());
        assert!(svg_cache::get(":/39.svg", 1.0).is_none());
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
}
