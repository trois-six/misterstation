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

/// The members of ES's `TextureData` guarded by `mMutex`.
#[derive(Debug, Default)]
struct Inner {
    path: String,
    /// `mDataRGBA`.
    data_rgba: Option<Vec<u8>>,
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

        let mut inner = self.lock();
        if inner.data_rgba.is_some() || inner.uploaded || inner.ram_generation != generation {
            return true;
        }

        // We want to rasterise this texture at a specific resolution. If the
        // source size variables are set then use them otherwise set them from
        // the parsed file
        inner.source_height = svg.source_height;
        inner.source_width = svg.source_width;
        inner.width = svg.width;
        inner.height = svg.height;
        inner.data_rgba = Some(svg.pixels);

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

        inner.data_rgba = Some(data_rgba);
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
            let data = resource_manager::get_file_data(&path);
            // is it an SVG?
            // ES bug fixed: ES compares `substr(size - 4)`, which throws
            // (crash) on paths shorter than 4 bytes; those are simply not
            // SVGs here.
            if path.ends_with(".svg") {
                self.lock().scalable = true;
                retval = self.init_svg_from_memory(data.as_slice());
            } else {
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
        let Some(data) = inner.data_rgba.as_deref() else {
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
