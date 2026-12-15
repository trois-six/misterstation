//! Port of `es-core/src/resources/TextureResource.{h,cpp}`.
//!
//! An OpenGL texture. Automatically recreates the texture with renderer
//! deinit/reinit.
//!
//! ES's statics (`sTextureDataManager`, `sTextureMap`, `sAllTextures`) are
//! main-thread state here; a resource is identified by a unique id where ES
//! uses its address.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use super::resource_manager::{self, IReloadable};
use super::texture_data::{BatoceraLoad, LoadStatus, TextureData, svg_cache};
use super::texture_data_manager::{TextureDataManager, TextureKey};
use crate::core::image_io::MaxSizeInfo;
use crate::core::math::{self, Vec2, Vec2i};
use crate::core::renderer::effects::{self, ImageEffects};
use crate::core::renderer::{self, Pixels, TextureRef};
use crate::core::settings;
use crate::core::utils::file_system_util;

/// `TextureKeyType`: canonical path, tile flag and Batocera's share id
/// (0: shared by every image; see [`share_id`]).
type TextureKeyType = (String, bool, u64);

thread_local! {
    /// `sTextureDataManager`: the texture data manager manages loading and
    /// unloading of filesystem based textures.
    static TEXTURE_DATA_MANAGER: TextureDataManager = TextureDataManager::new();
    /// `sTextureMap`: map of textures, used to prevent duplicate textures.
    static TEXTURE_MAP: RefCell<HashMap<TextureKeyType, Weak<TextureResource>>> =
        RefCell::new(HashMap::new());
    /// `sAllTextures`, used for memory management. Only the textures that
    /// manage their own texture data are ever looked at, so only those are
    /// registered.
    static ALL_TEXTURES: RefCell<BTreeMap<TextureKey, Weak<TextureResource>>> =
        const { RefCell::new(BTreeMap::new()) };
    /// The folders [`map_key_path`] found to be real folders (not symbolic
    /// links) or not: one entry per folder named before a `..` in a
    /// texture path (a theme's system folders).
    static REAL_FOLDERS: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
    /// Not in ES (owner's decision of 2026-12-15): the textures the last
    /// `reloadAll` (the return from a game) left for later, to queue on
    /// the loader thread after the next frame ([`queue_reloads`]).
    static RELOADS: RefCell<Vec<TextureKey>> = const { RefCell::new(Vec::new()) };
}

static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

/// The cache key of a baked variant: the source texture, its size and the
/// effects (with the display size when they depend on it).
type BakedKey = (TextureKey, (i32, i32), [u32; 8]);

thread_local! {
    /// Baked effect variants (batocera themes), shared by the components
    /// showing the same image with the same effects; weak like
    /// `sTextureMap`.
    static BAKED: RefCell<HashMap<BakedKey, Weak<BakedTexture>>> = RefCell::new(HashMap::new());
    /// Bytes of the live baked variants, counted in `MaxVRAM`.
    static BAKED_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// A texture with per-image effects baked in (`saturation`,
/// `roundCorners`, `grayscale` / `negative` / `shadow` shaders of batocera
/// themes): computed once from the source texture, drawn like any image.
/// Its memory counts in [`get_total_mem_usage`] while it lives.
#[derive(Debug)]
pub struct BakedTexture {
    key: BakedKey,
    texture: TextureRef,
    bytes: usize,
}

impl BakedTexture {
    /// The renderer texture.
    pub fn texture(&self) -> &TextureRef {
        &self.texture
    }

    /// Its size in texels (a source much larger than the display is
    /// reduced).
    #[cfg(test)]
    pub fn size(&self) -> Vec2i {
        Vec2i::new(self.texture.width() as i32, self.texture.height() as i32)
    }
}

impl Drop for BakedTexture {
    fn drop(&mut self) {
        let _ = BAKED_BYTES.try_with(|b| b.set(b.get().saturating_sub(self.bytes)));
        let _ = BAKED.try_with(|map| {
            if let Ok(mut map) = map.try_borrow_mut()
                && map.get(&self.key).is_some_and(|w| w.strong_count() == 0)
            {
                map.remove(&self.key);
            }
        });
    }
}

/// Bytes held by baked effect variants.
pub fn get_baked_mem_usage() -> usize {
    BAKED_BYTES.with(Cell::get)
}

thread_local! {
    /// Bytes held by animated images besides their textures (the files and
    /// the decoding buffers, see `animated_image`), counted in `MaxVRAM`.
    static ANIMATION_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// Adds `delta` bytes to the memory of animated images.
pub fn add_animation_mem(delta: isize) {
    let _ = ANIMATION_BYTES.try_with(|b| b.set(b.get().saturating_add_signed(delta)));
}

/// Batocera's `shareId` of an image with `shared` false: textures are
/// shared only between the images of the same element name (`getTag`).
/// Never 0 (the id of shared textures).
pub fn share_id(name: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    h.finish().max(1)
}

/// Runs `f` on `sTextureDataManager`.
pub fn with_manager<R>(f: impl FnOnce(&TextureDataManager) -> R) -> R {
    TEXTURE_DATA_MANAGER.with(f)
}

/// What a requester tells of the size it draws an image at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrawBound {
    /// `OptimizeVRAM` as ported for ES's rendering: the box (screen
    /// pixels, vertex rounding included) the image is drawn in at most
    /// (see [`TextureResource::get_bounded`]).
    Box(Vec2),
    /// Batocera's loading: the image's `MaxSizeInfo` (`getMaxSizeInfo`),
    /// the size Batocera rescales it to when it loads (see
    /// [`batocera_loading`]).
    Max(MaxSizeInfo),
}

/// Whether the textures created now load as Batocera's (owner's rule: a
/// `batocera` theme, or a Batocera installation): a bitmap larger than the
/// screen, or (`OptimizeVRAM`) than its requesters draw it, is rescaled
/// when it loads with Batocera's box filter
/// (`ImageIO::loadFromMemoryRGBA32`), on every renderer; RetroPie themes
/// elsewhere keep ES's whole images (and `OptimizeVRAM`'s 2x steps on the
/// software renderer).
pub fn batocera_loading() -> bool {
    crate::core::installation::is_batocera() || renderer::batocera_rendering()
}

/// How a dynamic texture is loaded when it is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    /// Decoded at once (ES's `block = true`).
    Block,
    /// Queued for the loader thread (ES's `block = false`).
    Queue,
    /// Batocera's `AsyncImages`: nothing is read until the texture is
    /// first drawn ([`TextureResource::request_load`]).
    OnDraw,
    /// Not in ES (owner's decision of 2026-12-14): nothing is read until
    /// the image asks for it, at once ([`TextureResource::load_now`]) or
    /// on the loader thread ([`TextureResource::load_in_background`]),
    /// dynamic or not (see [`TextureResource::get_deferred`]).
    Deferred,
}

/// `class TextureResource`.
#[derive(Debug)]
pub struct TextureResource {
    key: TextureKey,
    /// `mTextureData` is used for textures that are not loaded from a file -
    /// these ones are permanently allocated and cannot be loaded and
    /// unloaded based on resources
    texture_data: Option<Rc<TextureData>>,
    size: Cell<Vec2i>,
    source_size: Cell<Vec2>,
    force_load: Cell<bool>,
    /// An SVG: `rasterizeAt` sets its source size.
    scalable: bool,
    /// Created by [`TextureResource::get_deferred`] and not yet loaded
    /// for good ([`TextureResource::end_deferral`]): its image loads it,
    /// `rasterizeAt` and the renderer's `reload` leave it alone.
    deferred: Cell<bool>,
    /// A deferred texture taken out of the loader thread's queue by
    /// `unload` (a game launched): its image queues it again.
    unqueued: Cell<bool>,
    /// Not in ES (owner's decision of 2026-12-15): a texture holding its
    /// own data that `reload` (the return from a game) did not load: it
    /// is loaded when it is first bound, or before by the loader thread
    /// (see [`queue_reloads`]).
    reload_pending: Cell<bool>,
}

impl TextureResource {
    /// `TextureResource(path, tile, dynamic, block)`, with the draw bound
    /// of `OptimizeVRAM` (see [`TextureResource::get_bounded`]) and
    /// Batocera's `allowAsync` ([`Load::OnDraw`]).
    fn new(
        path: &str,
        tile: bool,
        dynamic: bool,
        load: Load,
        bound: Option<DrawBound>,
    ) -> Rc<Self> {
        let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
        let mut texture_data = None;
        let mut size = Vec2i::new(0, 0);
        let mut source_size = Vec2::new(0.0, 0.0);

        // Create a texture data object for this texture
        if !path.is_empty() {
            // If there is a path then the 'dynamic' flag tells us whether to
            // use the texture data manager to manage loading/unloading of
            // this texture
            let data = if dynamic {
                with_manager(|m| {
                    let data = m.add(key, tile);
                    data.init_from_path(path);
                    configure(&data, bound, tile);
                    // Load the texture - either blocking or async via the
                    // background thread (Batocera's AsyncImages: once it
                    // is drawn)
                    match load {
                        Load::Block => m.load(&data, true),
                        Load::Queue => m.load(&data, false),
                        Load::OnDraw | Load::Deferred => {}
                    }
                    data
                })
            } else {
                let data = Rc::new(TextureData::new(tile));
                texture_data = Some(data.clone());
                data.init_from_path(path);
                configure(&data, bound, tile);
                // Non-dynamic textures are always loaded immediately
                // (blocking), unless their image defers them
                if load != Load::Deferred {
                    data.load();
                }
                data
            };

            if load == Load::Block || (!dynamic && load != Load::Deferred) {
                size = Vec2i::new(data.width() as i32, data.height() as i32);
                source_size = Vec2::new(data.source_width(), data.source_height());
            }
            // When block=false && dynamic, sizes stay at (0,0) until
            // updateTextureSize() is called
        } else {
            // Create a texture managed by this class because it cannot be
            // dynamically loaded and unloaded
            let data = Rc::new(TextureData::new(tile));
            configure(&data, None, tile);
            texture_data = Some(data);
        }

        let own = texture_data.is_some();
        let tex = Rc::new(TextureResource {
            key,
            texture_data,
            size: Cell::new(size),
            source_size: Cell::new(source_size),
            force_load: Cell::new(false),
            scalable: path.ends_with(".svg"),
            deferred: Cell::new(load == Load::Deferred && !path.is_empty()),
            unqueued: Cell::new(false),
            reload_pending: Cell::new(false),
        });
        if own {
            ALL_TEXTURES.with(|all| all.borrow_mut().insert(key, Rc::downgrade(&tex)));
        }
        tex
    }

    /// `initFromPixels`: only valid for a texture without a path.
    pub fn init_from_pixels(&self, data_rgba: &[u8], width: usize, height: usize) {
        // This is only valid if we have a local texture data object
        let Some(data) = &self.texture_data else {
            log::error!("TextureResource::initFromPixels on a file texture");
            return;
        };
        data.release_vram();
        data.release_ram();
        data.init_from_rgba(data_rgba, width, height);
        // Cache the image dimensions
        self.size.set(Vec2i::new(width as i32, height as i32));
        self.source_size
            .set(Vec2::new(data.source_width(), data.source_height()));
    }

    /// `initFromMemory`: decodes an image file held in memory; only valid
    /// for a texture without a path.
    pub fn init_from_memory(&self, file_data: &[u8]) {
        // This is only valid if we have a local texture data object
        let Some(data) = &self.texture_data else {
            log::error!("TextureResource::initFromMemory on a file texture");
            return;
        };
        data.release_vram();
        data.release_ram();
        data.init_image_from_memory(file_data);
        // Get the size from the texture data
        self.size
            .set(Vec2i::new(data.width() as i32, data.height() as i32));
        self.source_size
            .set(Vec2::new(data.source_width(), data.source_height()));
    }

    /// An animation frame (see `animated_image`): the texture without a
    /// path shows `rgba` (`width x height`, rows bottom-up). Once uploaded,
    /// the renderer texture is updated in place (`Renderer::updateTexture`);
    /// the image's size is its source size, so components size it like a
    /// file's image.
    pub fn set_frame_pixels(&self, rgba: &[u8], width: usize, height: usize) {
        let Some(data) = &self.texture_data else {
            log::error!("TextureResource::setFramePixels on a file texture");
            return;
        };
        match data.texture() {
            Some(texture)
                if texture.width() as usize == width && texture.height() as usize == height =>
            {
                texture.update(0, 0, width as u32, height as u32, rgba);
            }
            _ => {
                data.release_vram();
                data.release_ram();
                data.init_from_rgba(rgba, width, height);
            }
        }
        self.size.set(Vec2i::new(width as i32, height as i32));
        self.source_size.set(Vec2::new(width as f32, height as f32));
    }

    /// Whether a texture without a path holds its pixels (in RAM or
    /// uploaded): false once `Window::deinit` released them.
    pub fn has_pixels(&self) -> bool {
        self.texture_data
            .as_ref()
            .is_some_and(|d| d.load_status() == LoadStatus::Loaded)
    }

    /// `getSize`.
    pub fn get_size(&self) -> Vec2i {
        self.size.get()
    }

    /// `isTiled`.
    pub fn is_tiled(&self) -> bool {
        if let Some(data) = &self.texture_data {
            return data.tiled();
        }
        with_manager(|m| m.get(self.key, false)).is_some_and(|d| d.tiled())
    }

    /// Batocera's `isScalable`: an SVG image.
    pub fn is_scalable(&self) -> bool {
        self.scalable
    }

    /// Whether the texture holds its own data (ES's non-dynamic textures
    /// and those without a file), never released under `MaxVRAM`.
    pub fn is_owned(&self) -> bool {
        self.texture_data.is_some()
    }

    /// `bind`: binds the texture (or the blank texture while it loads).
    pub fn bind(&self) -> bool {
        if let Some(data) = &self.texture_data {
            // Not in ES: a texture the return from a game left for later
            // is loaded before it is drawn (as ES's `reload` had loaded it)
            if self.reload_pending.get() {
                self.finish_reload(data);
            }
            data.upload_and_bind();
            true
        } else {
            with_manager(|m| m.bind(self.key))
        }
    }

    /// `TextureResource::get`. ES's defaults are `tile = false`,
    /// `force_load = false`, `dynamic = true`, `block = true`. The image is
    /// kept whole (an existing texture shared with a bounded requester is
    /// reloaded whole, see [`TextureResource::get_bounded`]).
    pub fn get(
        path: &str,
        tile: bool,
        force_load: bool,
        dynamic: bool,
        block: bool,
    ) -> Rc<TextureResource> {
        Self::get_bounded(path, tile, force_load, dynamic, block, None, true)
    }

    /// [`TextureResource::get`] for a requester drawing the image in
    /// `bound` (screen pixels, rounding included) at most, or at any size
    /// (`None`).
    ///
    /// Batocera's `OptimizeVRAM` (see `texture_data::reduce`): a bitmap is
    /// kept reduced by the whole 2x box steps the software renderer would
    /// minify it by anyway at any size within the bound, so it is drawn
    /// pixel for pixel as the whole image while taking 4, 16... times less
    /// memory. The bound of a shared texture covers all its requesters: a
    /// larger request reloads it. A requester not drawing yet (a hidden
    /// image) passes `grow = false`: its bound is used for a texture it
    /// creates, an existing one is left as it is.
    pub fn get_bounded(
        path: &str,
        tile: bool,
        force_load: bool,
        dynamic: bool,
        block: bool,
        bound: Option<DrawBound>,
        grow: bool,
    ) -> Rc<TextureResource> {
        Self::get_shared(path, tile, force_load, dynamic, block, bound, grow, 0)
    }

    /// [`TextureResource::get_bounded`] with Batocera's share id: an image
    /// whose `shared` property is false gets a texture of its own, shared
    /// only with the images of the same element name ([`share_id`]; 0:
    /// shared with every image).
    #[allow(clippy::too_many_arguments)]
    pub fn get_shared(
        path: &str,
        tile: bool,
        force_load: bool,
        dynamic: bool,
        block: bool,
        bound: Option<DrawBound>,
        grow: bool,
        share: u64,
    ) -> Rc<TextureResource> {
        let load = if block { Load::Block } else { Load::Queue };
        Self::get_with(path, tile, force_load, dynamic, load, bound, grow, share)
    }

    /// Batocera's `TextureResource::get` with `AsyncImages` (`allowAsync`):
    /// the dynamic texture of `path` for an image that has not drawn it
    /// yet ([`TextureResource::get_shared`]'s `grow = false`). A texture it
    /// creates reads nothing until [`TextureResource::request_load`]
    /// queues it for the loader thread, at its first draw; its size is
    /// known once loaded ([`TextureResource::update_texture_size`]).
    pub fn get_on_draw(path: &str, tile: bool, bound: Option<DrawBound>, share: u64) -> Rc<Self> {
        Self::get_with(path, tile, false, true, Load::OnDraw, bound, false, share)
    }

    /// Not in ES (owner's decision of 2026-12-14, the system view's
    /// assets loaded visible first): [`TextureResource::get_shared`] for an
    /// image that loads its file later, `dynamic` or not. A texture it
    /// creates reads nothing until [`TextureResource::load_now`] or
    /// [`TextureResource::load_in_background`]; once loaded, its image
    /// ends the deferral ([`TextureResource::end_deferral`]) and it is
    /// the texture ES's request would have made. A texture found loaded
    /// (shared with another image) is that texture.
    #[must_use]
    pub fn get_deferred(
        path: &str,
        tile: bool,
        dynamic: bool,
        bound: Option<DrawBound>,
        share: u64,
    ) -> Rc<Self> {
        Self::get_with(
            path,
            tile,
            false,
            dynamic,
            Load::Deferred,
            bound,
            false,
            share,
        )
    }

    /// The body of [`TextureResource::get_shared`].
    #[allow(clippy::too_many_arguments)]
    fn get_with(
        path: &str,
        tile: bool,
        force_load: bool,
        dynamic: bool,
        load: Load,
        bound: Option<DrawBound>,
        grow: bool,
        share: u64,
    ) -> Rc<TextureResource> {
        // Avoid getCanonicalPath here — it calls stat on every path component
        // to resolve symlinks, which blocks the main thread. Use
        // getGenericPath (pure string normalization) instead. Built-in
        // resource paths starting with ":/" are passed through as-is.
        let canonical_path = if path.starts_with(":/") {
            path.to_owned()
        } else {
            file_system_util::get_generic_path(path)
        };
        if canonical_path.is_empty() {
            let tex = TextureResource::new("", tile, false, Load::Block, None);
            //make sure we get properly deinitialized even though we do
            //nothing on reinitialization
            resource_manager::add_reloadable(Rc::downgrade(&tex) as Weak<dyn IReloadable>);
            return tex;
        }

        // Deliberate difference: the map is keyed by the file the path
        // names, `folder/..` pairs removed (see `map_key_path`): the
        // systems of a theme set name the files of a shared theme file
        // through their own folder (RetroPie carbon's art, as
        // `.../carbon/<system>/../art/...`) and share one texture of each
        // instead of loading it once per system. The texture loads from
        // the path of its first requester, as ES's would.
        // (SVGs are not in the map)
        let same_file = if canonical_path.ends_with(".svg") {
            None
        } else {
            match map_key_path(&canonical_path) {
                Cow::Owned(same_file) => Some(same_file),
                Cow::Borrowed(_) => None,
            }
        };
        // (the path loaded, and the key)
        let (path, key): (Option<String>, TextureKeyType) = match same_file {
            Some(same_file) => (Some(canonical_path), (same_file, tile, share)),
            None => (None, (canonical_path, tile, share)),
        };
        let found = TEXTURE_MAP.with(|map| map.borrow().get(&key).and_then(Weak::upgrade));
        if let Some(tex) = found {
            if let Some(data) = tex.peek_data().filter(|_| grow) {
                tex.apply_draw_bound(&data, bound);
            }
            tex.load_as_requested(load);
            return tex;
        }

        // need to create it
        let path = path.as_deref().unwrap_or(&key.0);
        let tex = TextureResource::new(path, tile, dynamic, load, bound);
        // When block=false, pass enableLoading=false to avoid re-triggering a
        // synchronous load — the constructor already queued it for async
        // loading via TextureLoader (or left it for its first draw).
        let data = with_manager(|m| m.get(tex.key, load == Load::Block));

        // is it an SVG?
        if !key.0.ends_with(".svg") {
            // Probably not. Add it to our map. We don't add SVGs because 2
            // svgs might be rasterized at different sizes
            let weak = Rc::downgrade(&tex);
            TEXTURE_MAP.with(|map| {
                let mut map = map.borrow_mut();
                // ES bug fixed: the entries of dropped textures stayed in
                // the map, one per file ever shown (every game image met
                // while scrolling). They are dropped when the map is full,
                // before it grows: at most about twice the textures alive
                // at once, amortized constant cost.
                if map.len() == map.capacity() {
                    map.retain(|_, w| w.strong_count() > 0);
                }
                map.insert(key, weak);
            });
        }

        // Add it to the reloadable list
        resource_manager::add_reloadable(Rc::downgrade(&tex) as Weak<dyn IReloadable>);

        // Force load it if necessary. Note that it may get dumped from VRAM
        // if we run low
        if force_load {
            tex.force_load.set(force_load);
            // ES bug fixed: ES dereferences a null pointer here for a
            // non-dynamic texture (it is not in the manager); nothing to do.
            if let Some(data) = data {
                data.load();
            }
        }

        tex
    }

    /// A texture found in the map whose size is still unknown (left for
    /// its first draw, or queued) is loaded as the new requester asks: at
    /// once for a blocking one, queued for an asynchronous one.
    ///
    /// ES bug fixed: a blocking requester of a texture still loading in
    /// the background got no size (`setImage` after `setImageAsync` of the
    /// same file): its image was never laid out. The same holds for a
    /// texture left for its first draw (Batocera's `AsyncImages`).
    fn load_as_requested(&self, load: Load) {
        if matches!(load, Load::OnDraw | Load::Deferred) || self.size.get() != Vec2i::new(0, 0) {
            return;
        }
        // a deferred texture of another image, not loaded yet: loaded at
        // once for this one, as ES's non-dynamic textures always are
        if let Some(data) = &self.texture_data {
            if data.load_status() == LoadStatus::Loading {
                data.load();
                self.update_texture_size();
            }
            return;
        }
        with_manager(|m| {
            if let Some(data) = m.peek(self.key)
                && data.load_status() == LoadStatus::Loading
            {
                m.load(&data, load == Load::Block);
            }
        });
        if load == Load::Block {
            self.update_texture_size();
        }
    }

    /// Batocera's `reload()` of a texture created by
    /// [`TextureResource::get_on_draw`], when its image is first drawn:
    /// the texture becomes the most recently used and, if not loaded, is
    /// queued at the front of the loader thread's queue (making room under
    /// `MaxVRAM` first, as every load does).
    pub fn request_load(&self) {
        if self.texture_data.is_none() {
            with_manager(|m| {
                m.get(self.key, true);
            });
        }
    }

    /// Batocera's `reload()` from `SystemView::ensureTexture` (its
    /// `preloadExtraNeighbours`): a texture created by
    /// [`TextureResource::get_on_draw`] whose pixels are not in memory
    /// (never loaded, or evicted under `MaxVRAM`) is queued as by
    /// [`TextureResource::request_load`]; a loaded one is left where it is.
    /// Returns true when it was queued.
    pub fn preload(&self) -> bool {
        if self.texture_data.is_some() {
            return false;
        }
        with_manager(|m| {
            let unloaded = m
                .peek(self.key)
                .is_some_and(|d| d.load_status() == LoadStatus::Loading);
            if unloaded {
                m.get(self.key, true);
            }
            unloaded
        })
    }

    /// The texture becomes the most recently used (the last one `MaxVRAM`
    /// evicts), loaded or not, without being loaded (Batocera's
    /// `MOVETOTOPONLY`).
    pub fn touch(&self) {
        if self.texture_data.is_none() {
            with_manager(|m| {
                m.get(self.key, false);
            });
        }
    }

    /// Releases the pixels of a texture without a path (an animation's
    /// frame, see `animated_image`): its owner sets them again
    /// ([`TextureResource::set_frame_pixels`]) before it is drawn next.
    pub fn release_frame_pixels(&self) {
        if let Some(data) = &self.texture_data {
            data.release_vram();
            data.release_ram();
        }
    }

    /// Batocera's `cancelAsync`: the texture leaves the loader thread's
    /// queue (an image hidden before its texture was loaded).
    pub fn cancel_load(&self) {
        if self.texture_data.is_none() {
            with_manager(|m| m.cancel_async(self.key));
        }
    }

    /// `OptimizeVRAM`: one more requester draws this texture in `bound` at
    /// most (`None`: at any size; see [`TextureResource::get_bounded`]).
    /// Pixels reduced more than the new bound allows are reloaded at once
    /// (blocking, before they are drawn again).
    ///
    /// With Batocera's loading, Batocera's `setMaxSize`: a larger size
    /// than the pixels were rescaled for reloads them.
    pub fn request_draw_bound(&self, bound: Option<DrawBound>) {
        let Some(data) = self.peek_data() else { return };
        // a whole texture stays whole: nothing to tell
        if data.is_bounded() || data.is_batocera_load() {
            self.apply_draw_bound(&data, bound);
        }
    }

    fn apply_draw_bound(&self, data: &Rc<TextureData>, bound: Option<DrawBound>) {
        let reload = if data.is_batocera_load() {
            max_size(bound).is_some_and(|m| data.request_max_size(m))
        } else {
            data.request_draw_bound(draw_bound(bound, data.tiled()))
        };
        if reload {
            data.release_vram();
            data.release_ram();
            if self.texture_data.is_some() {
                data.load();
            } else {
                with_manager(|m| m.load(data, true));
            }
            // Batocera's rescale: the texels' size changed (the source
            // size stays the image's)
            if data.is_batocera_load() && data.load_status() == LoadStatus::Loaded {
                self.size
                    .set(Vec2i::new(data.width() as i32, data.height() as i32));
            }
        }
    }

    /// The texture data, without making it the most recently used.
    fn peek_data(&self) -> Option<Rc<TextureData>> {
        match &self.texture_data {
            Some(data) => Some(data.clone()),
            None => with_manager(|m| m.peek(self.key)),
        }
    }

    /// The 2x box steps `OptimizeVRAM` reduced the loaded pixels by.
    #[cfg(test)]
    pub fn reduction(&self) -> u32 {
        self.peek_data().map_or(0, |d| d.reduction())
    }

    /// `rasterizeAt`: for scalable source images in textures we want to set
    /// the resolution to rasterize at.
    pub fn rasterize_at(&self, width: usize, height: usize) {
        let data = match &self.texture_data {
            Some(data) => Some(data.clone()),
            None => with_manager(|m| m.get(self.key, true)),
        };
        // ES quirk: the source size of any texture is set, including a
        // bitmap shared by every image showing the file (`sTextureMap`):
        // an image sized after another one takes that image's size as the
        // file's. Themes rely on it: pixel-metadata's game list draws its
        // background extra, which has no size, at the full screen size of
        // the view's built-in background showing the same file.
        // ES bug fixed: a raster at 0x0 (a tiled image without a size) no
        // longer zeroes a bitmap's source size, which stopped every later
        // resize of the images showing it. With Batocera's rendering (a
        // Batocera theme) a bitmap keeps the file's size, as Batocera's
        // images size themselves from `getPhysicalSize`.
        let batocera = crate::core::renderer::batocera_rendering();
        let bitmap_follows = !batocera && width > 0 && height > 0;
        let cur = self.source_size.get();
        if self.scalable && batocera && cur.x > 0.0 && cur.y > 0.0 {
            // Batocera's `getPhysicalSize` of an SVG keeps the file's aspect
            // ratio: rasterized larger (`TextureData::rasterizeAt` reloads
            // only then), the height requested and the width derived from
            // it; smaller, unchanged. ES's whole-pixel size made an option
            // list's arrows (resized from it) a third of a pixel narrower
            // each, and the KEYBOARD VARIANT description wrapped a word
            // later than on Batocera
            if (math::round(cur.y) as usize) < height && (math::round(cur.x) as usize) != width {
                self.source_size
                    .set(Vec2::new(height as f32 * cur.x / cur.y, height as f32));
            }
        } else if self.scalable || bitmap_follows {
            self.source_size.set(Vec2::new(width as f32, height as f32));
        }
        let Some(data) = data else { return };
        data.set_source_size(width as f32, height as f32);
        // (a deferred texture is loaded by its image)
        if self.force_load.get() || (self.texture_data.is_some() && !self.deferred.get()) {
            data.load();
        }
    }

    /// Not in ES: whether the texture's file is still to be read (or, for
    /// an SVG, its raster at the size asked for to be made): neither
    /// loaded nor failed.
    pub fn is_load_pending(&self) -> bool {
        let data = match &self.texture_data {
            Some(data) => Some(data.clone()),
            None => with_manager(|m| m.peek(self.key)),
        };
        data.is_some_and(|d| d.load_status() == LoadStatus::Loading)
    }

    /// Not in ES: a texture of [`TextureResource::get_deferred`] whose
    /// image laid it out is loaded at once (blocking): its file read, or
    /// an SVG rasterized at the size asked for. A dynamic one is loaded
    /// as a blocking request of ES's loads it (room made under `MaxVRAM`
    /// first). Its size is known afterwards.
    pub fn load_now(&self) {
        match &self.texture_data {
            Some(data) => {
                if data.load_status() == LoadStatus::Loading {
                    // (not decoded again by the loader thread)
                    with_manager(|m| m.unqueue(data));
                    data.load();
                }
            }
            None => with_manager(|m| {
                if let Some(data) = m.get(self.key, false) {
                    m.load(&data, true);
                }
            }),
        }
        self.update_texture_size();
    }

    /// Not in ES: a texture of [`TextureResource::get_deferred`] is
    /// queued at the front of the loader thread's queue (ES's
    /// `TextureLoader`), unless loaded; a dynamic one is made the most
    /// recently used and room is made for it under `MaxVRAM` first, as
    /// for any load. The loader wakes the main loop when it is done.
    pub fn load_in_background(&self) {
        match &self.texture_data {
            Some(data) => with_manager(|m| m.queue(data)),
            None => with_manager(|m| {
                if let Some(data) = m.get(self.key, false) {
                    m.load(&data, false);
                }
            }),
        }
    }

    /// Not in ES: the image of a texture of
    /// [`TextureResource::get_deferred`] is laid out and drawn: the
    /// texture behaves as ES's from now on.
    pub fn end_deferral(&self) {
        self.deferred.set(false);
    }

    /// Not in ES: whether the deferred texture left the loader thread's
    /// queue since the last call (`unload`, a game launched).
    pub fn take_unqueued(&self) -> bool {
        self.unqueued.take()
    }

    /// Not in ES (owner's decision of 2026-12-15): a texture the return
    /// from a game left for later ([`IReloadable::reload`]) is loaded at
    /// once (blocking), unless the loader thread already did.
    fn finish_reload(&self, data: &TextureData) {
        self.reload_pending.set(false);
        if data.load_status() == LoadStatus::Loading {
            // (not decoded again by the loader thread)
            with_manager(|m| m.unqueue(data));
            data.load();
        }
    }

    /// Not in ES: whether the return from a game left the texture for
    /// later and it is not loaded yet (see [`IReloadable::reload`]).
    #[must_use]
    pub fn is_reload_pending(&self) -> bool {
        self.reload_pending.get()
            && self
                .texture_data
                .as_ref()
                .is_some_and(|d| d.load_status() == LoadStatus::Loading)
    }

    /// Not in ES: a texture the return from a game left for later goes to
    /// the front of the loader thread's queue (its owner is about to draw
    /// it: the system view's logos around the selected system).
    pub fn hurry_reload(&self) {
        if self.reload_pending.get()
            && let Some(data) = &self.texture_data
        {
            with_manager(|m| m.queue(data));
        }
    }

    /// `getSourceImageSize`.
    pub fn get_source_image_size(&self) -> Vec2 {
        self.source_size.get()
    }

    /// `updateTextureSize`: check if asynchronously-loaded texture data is
    /// ready and update cached sizes. Returns true if sizes are available
    /// (texture loaded or failed), false if still pending.
    pub fn update_texture_size(&self) -> bool {
        // If sizes are already known, nothing to do
        if self.size.get() != Vec2i::new(0, 0) {
            return true;
        }

        // Get the texture data without triggering a load
        let data = match &self.texture_data {
            Some(data) => Some(data.clone()),
            None => with_manager(|m| m.get(self.key, false)),
        };

        let Some(data) = data else { return false };

        match data.load_status() {
            LoadStatus::Loaded => {
                // The background thread has finished — read dimensions now
                self.size
                    .set(Vec2i::new(data.width() as i32, data.height() as i32));
                self.source_size
                    .set(Vec2::new(data.source_width(), data.source_height()));
                true
            }
            // Permanently failed (e.g. file not found). Treat as done so
            // callers don't keep polling. The size stays (0,0) — image
            // simply won't display.
            LoadStatus::Failed => true,
            LoadStatus::Loading => false,
        }
    }

    /// `isInitialized`.
    pub fn is_initialized(&self) -> bool {
        true
    }

    /// `getTotalMemUsage`: an approximation of total VRAM used by textures
    /// (in bytes).
    pub fn get_total_mem_usage() -> usize {
        get_total_mem_usage()
    }

    /// `getTotalTextureSize`: the number of bytes that would be used if all
    /// textures were in memory.
    pub fn get_total_texture_size() -> usize {
        let mut total = 0;
        // Count up all textures that manage their own texture data
        ALL_TEXTURES.with(|all| {
            for tex in all.borrow().values().filter_map(Weak::upgrade) {
                let size = tex.get_size();
                total += (size.x * size.y * 4) as usize;
            }
        });
        // Now get the total memory from the manager
        total + with_manager(TextureDataManager::get_total_size)
    }

    /// `nextBindGeneration`: advance the per-frame counter the texture cache
    /// uses to protect recently-rendered textures from eviction. Called by
    /// `Window::render()`.
    pub fn next_bind_generation() {
        with_manager(TextureDataManager::next_bind_generation);
    }

    /// The texture data, managed or owned (`nullptr` when the manager no
    /// longer knows it).
    pub fn texture_data(&self) -> Option<Rc<TextureData>> {
        match &self.texture_data {
            Some(data) => Some(data.clone()),
            None => with_manager(|m| m.get(self.key, false)),
        }
    }

    /// The file the texture loads from (MiSTer's menu core names the
    /// pictures it uploads ahead by it): `None` without one, or when the
    /// manager no longer knows the texture.
    #[must_use]
    pub fn file_path(&self) -> Option<String> {
        let data = match &self.texture_data {
            Some(data) => data.clone(),
            None => with_manager(|m| m.peek(self.key))?,
        };
        let path = data.shared().path();
        (!path.is_empty()).then_some(path)
    }

    /// The identity the texture data manager knows this texture by.
    #[cfg(test)]
    pub fn key(&self) -> TextureKey {
        self.key
    }

    /// This texture with `effects` baked in for a display size of
    /// `display` pixels: computed once from the loaded pixels and shared
    /// while some component holds it. `None` while the texture is not
    /// loaded (bind it first) or when there is no effect.
    pub fn baked(&self, effects: &ImageEffects, display: Vec2) -> Option<Rc<BakedTexture>> {
        if effects.is_identity() {
            return None;
        }
        let size = self.get_size();
        let key: BakedKey = (self.key, (size.x, size.y), effects.key(display));
        if let Some(found) = BAKED.with(|map| map.borrow().get(&key).and_then(Weak::upgrade)) {
            return Some(found);
        }
        // the texels are read: kept in RAM with a GPU backend too
        let texture = self.texture_data()?.texture_with_texels()?;
        let img = {
            let pixels = texture.pixels();
            let Pixels::Rgba(src) = &*pixels else {
                return None;
            };
            effects::bake_image(
                src,
                texture.width() as usize,
                texture.height() as usize,
                display,
                effects,
            )
        };
        let bytes = img.width * img.height * 4;
        let baked = Rc::new(BakedTexture {
            key,
            texture: effects::texture_of(img),
            bytes,
        });
        BAKED_BYTES.with(|b| b.set(b.get() + bytes));
        BAKED.with(|map| map.borrow_mut().insert(key, Rc::downgrade(&baked)));
        Some(baked)
    }
}

/// Whether `OptimizeVRAM` (Batocera's "OPTIMIZE IMAGES VRAM USE") reduces
/// bitmaps: the setting is on and the software renderer draws the screen
/// unrotated. GPU renderers sample the base level (ES's `GL_LINEAR`, no
/// mipmaps), so a reduced texture would be drawn differently there; a
/// screen rotated by 90 or 270 degrees draws images as triangles, which
/// sample the base level too.
pub fn optimize_vram() -> bool {
    settings::get_bool("OptimizeVRAM")
        && settings::get_string_with("Renderer", |r| r == "software")
        && renderer::get_screen_rotate() == 0
}

/// Whether images load when they are first drawn: Batocera's
/// `AsyncImages` ("ASYNC IMAGE LOADING"), applied by `ImageComponent` to
/// its dynamic images (see `image_component`).
///
/// Its default follows the owner's installation rule (see
/// `docs/research/decisions.md`): on (Batocera's default) with a
/// `batocera` theme and on a Batocera installation, off (ES's
/// synchronous loading) for RetroPie themes elsewhere. A value the user
/// set wins everywhere.
pub fn async_images() -> bool {
    settings::get_bool_stored("AsyncImages").unwrap_or_else(async_images_default)
}

/// The default of [`async_images`] for the current theme and
/// installation.
fn async_images_default() -> bool {
    crate::core::installation::is_batocera() || renderer::batocera_rendering()
}

/// Sets [`async_images`] from the menu: stored only when it changes, and
/// removed when it is set back to its default for the current theme.
pub fn set_async_images(on: bool) {
    if on != async_images() {
        settings::set_bool_unless_default("AsyncImages", on, async_images_default());
    }
}

/// The `sTextureMap` key of the generic path `path`: `path` without its
/// `folder/..` pairs when `folder` is a real folder (not a symbolic link),
/// which names the same file (`theme_data`'s theme file key, with the
/// folders checked once for the program's life: a theme's system folders,
/// one `lstat` each). Any other path (relative, with `.` or empty
/// components, a link or a missing folder before `..`, `:/` resources) is
/// its own key.
fn map_key_path(path: &str) -> Cow<'_, str> {
    if !path.starts_with('/') || !path.contains("/../") {
        return Cow::Borrowed(path);
    }

    let mut key = String::with_capacity(path.len());
    for part in path[1..].split('/') {
        match part {
            "" | "." => return Cow::Borrowed(path),
            ".." => {
                // `key/..` is the folder holding `key` when `key` is a real
                // folder
                if key.is_empty() || !is_real_folder(&key) {
                    return Cow::Borrowed(path);
                }
                let parent = key.rfind('/').unwrap_or(0);
                key.truncate(parent);
            }
            _ => {
                key.push('/');
                key.push_str(part);
            }
        }
    }
    if key.is_empty() {
        return Cow::Borrowed(path);
    }
    Cow::Owned(key)
}

/// `path` is a folder and not a symbolic link (`lstat`: the components
/// before it may be links), checked once.
fn is_real_folder(path: &str) -> bool {
    if let Some(known) = REAL_FOLDERS.with(|f| f.borrow().get(path).copied()) {
        return known;
    }
    let real = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    REAL_FOLDERS.with(|f| f.borrow_mut().insert(path.to_owned(), real));
    real
}

/// A requester's draw bound as the texture data keeps it: `None` when
/// `OptimizeVRAM` doesn't apply.
fn draw_bound(bound: Option<DrawBound>, tile: bool) -> Option<(f32, f32)> {
    match bound {
        Some(DrawBound::Box(b)) if !tile && optimize_vram() => Some((b.x, b.y)),
        _ => None,
    }
}

/// A requester's `MaxSizeInfo` as Batocera's texture data keeps it
/// (`setMaxSize`): only with `OptimizeVRAM`, and when not empty.
fn max_size(bound: Option<DrawBound>) -> Option<MaxSizeInfo> {
    match bound {
        Some(DrawBound::Max(m)) if !m.is_empty() && settings::get_bool("OptimizeVRAM") => Some(m),
        _ => None,
    }
}

/// Sets how a new texture data loads: as Batocera's
/// ([`batocera_loading`]) or with ES's `OptimizeVRAM` bound.
fn configure(data: &TextureData, bound: Option<DrawBound>, tile: bool) {
    if batocera_loading() {
        data.set_batocera_load(BatoceraLoad {
            screen: (renderer::get_screen_width(), renderer::get_screen_height()),
            max_size: max_size(bound),
        });
    } else {
        data.set_draw_bound(draw_bound(bound, tile));
    }
}

/// Not in ES (owner's decision of 2026-12-15): whether the last
/// `reloadAll` (the return from a game) left textures for later that are
/// not queued yet ([`queue_reloads`]). One borrow, no allocation.
#[must_use]
pub fn reloads_waiting() -> bool {
    RELOADS.with(|r| !r.borrow().is_empty())
}

/// Not in ES (owner's decision of 2026-12-15, the return from a game drawn
/// first): after the first frame since the return drew (and so loaded)
/// the textures it shows, the others `reloadAll` left for later go to the
/// loader thread's queue, the first left for later loaded last (the queue
/// takes the newest request first); an owner may then put its own at the
/// front ([`TextureResource::hurry_reload`]). The loader wakes the main
/// loop after each, and stops with the last: nothing runs afterwards.
pub fn queue_reloads() {
    let keys = RELOADS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    for key in &keys {
        let tex = ALL_TEXTURES.with(|all| all.borrow().get(key).and_then(Weak::upgrade));
        if let Some(tex) = tex {
            tex.hurry_reload();
        }
    }
    // (the list's buffer is kept for the next return)
    RELOADS.with(|r| {
        let mut r = r.borrow_mut();
        if r.is_empty() {
            let mut keys = keys;
            keys.clear();
            *r = keys;
        }
    });
}

/// `TextureResource::getTotalMemUsage`.
pub fn get_total_mem_usage() -> usize {
    let mut total = 0;
    // Count up all textures that manage their own texture data
    ALL_TEXTURES.with(|all| {
        for tex in all.borrow().values().filter_map(Weak::upgrade) {
            if let Some(data) = &tex.texture_data {
                total += data.get_vram_usage();
            }
        }
    });
    with_manager(|m| {
        // Now get the committed memory from the manager
        total += m.get_committed_size();
        // And the size of the loading queue
        total += m.get_queue_size();
    });
    // Baked effect variants (batocera themes; 0 otherwise)
    total += get_baked_mem_usage();
    // Animated images' files and buffers (batocera themes; 0 otherwise)
    total += ANIMATION_BYTES.with(Cell::get);
    // The resident resource SVG rasters (not in ES)
    total += svg_cache::mem_usage();
    // The software renderer's free large blocks (not in ES)
    total + crate::core::renderer::software::blocks::pooled_bytes()
}

impl IReloadable for TextureResource {
    /// `unload`: release the texture's resources.
    fn unload(&self) -> bool {
        let data = match &self.texture_data {
            None => with_manager(|m| m.get(self.key, false)),
            Some(data) => Some(data.clone()),
        };

        // Not in ES: a deferred texture still to load is not loaded while
        // a game runs (its image queues it again)
        if self.deferred.get()
            && let Some(data) = &data
            && data.load_status() == LoadStatus::Loading
        {
            with_manager(|m| m.unqueue(data));
            self.unqueued.set(true);
        }

        // Not in ES: nor one the last return from a game left for later;
        // the next `reload` leaves it for later again
        if self.reload_pending.get()
            && let Some(data) = &data
            && data.load_status() == LoadStatus::Loading
        {
            with_manager(|m| m.unqueue(data));
            return true;
        }

        if let Some(data) = data
            && data.load_status() == LoadStatus::Loaded
        {
            data.release_vram();
            data.release_ram();

            return true;
        }

        false
    }

    /// `reload`.
    fn reload(&self) {
        // For dynamically loaded textures the texture manager will load them
        // on demand. For manually loaded textures we have to reload them here
        // (not those an image still defers: it loads them)
        //
        // Not in ES (owner's decision of 2026-12-15, the return from a game
        // drawn first): a texture read from a file is not loaded here but
        // when it is first bound (the view returned to draws its visible
        // ones in its first frame, as ES's would), or before by the loader
        // thread after that frame ([`queue_reloads`]). Its pixels are the
        // same: its size and source size did not change.
        if let Some(data) = &self.texture_data
            && !self.deferred.get()
            && data.load_status() == LoadStatus::Loading
        {
            if data.shared().has_path() {
                self.reload_pending.set(true);
                RELOADS.with(|r| r.borrow_mut().push(self.key));
            } else {
                data.load();
            }
        }

        // Uncomment this 2 lines in future release in order to reload texture
        // VRAM exactly as it was before. This is commented because it needs
        // true images async loading, or it will be very long

        // else if (mTextureData == nullptr)
        //	 sTextureDataManager.get(this);
    }
}

impl Drop for TextureResource {
    /// `~TextureResource`.
    fn drop(&mut self) {
        // The thread-local state may already be gone at thread exit.
        if self.texture_data.is_none() {
            let _ = TEXTURE_DATA_MANAGER.try_with(|m| m.remove(self.key));
        }

        let _ = ALL_TEXTURES.try_with(|all| {
            if let Ok(mut all) = all.try_borrow_mut() {
                all.remove(&self.key);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn write_png(path: &std::path::Path, w: u32, h: u32) {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255]));
        img.save(path).unwrap();
    }

    #[test]
    fn dedup_by_path_and_tile_except_svg() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("a.png");
        let svg = dir.path().join("a.svg");
        write_png(&png, 4, 2);
        std::fs::write(
            &svg,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"4\"/>",
        )
        .unwrap();
        let png = png.to_str().unwrap();
        let svg = svg.to_str().unwrap();

        let a = TextureResource::get(png, false, false, true, true);
        let b = TextureResource::get(&format!("{png}/"), false, false, true, true);
        let c = TextureResource::get(png, true, false, true, true);
        assert!(Rc::ptr_eq(&a, &b));
        assert!(!Rc::ptr_eq(&a, &c));
        assert_eq!(a.get_size(), Vec2i::new(4, 2));
        assert_eq!(a.get_source_image_size(), Vec2::new(4.0, 2.0));
        assert!(c.is_tiled());

        let s1 = TextureResource::get(svg, false, false, true, true);
        let s2 = TextureResource::get(svg, false, false, true, true);
        assert!(!Rc::ptr_eq(&s1, &s2));
        assert_eq!(s1.get_size(), Vec2i::new(8, 4));

        // The map holds weak references only.
        let key = a.key();
        drop((a, b));
        assert!(with_manager(|m| m.get(key, false)).is_none());
        let d = TextureResource::get(png, false, false, true, true);
        assert_ne!(d.key(), key);
    }

    #[test]
    fn files_named_through_their_folder_share_a_texture() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        for d in [
            "theme/snes",
            "theme/nes",
            "theme/art",
            "other/sub",
            "other/art",
        ] {
            std::fs::create_dir_all(format!("{root}/{d}")).unwrap();
        }
        write_png(
            std::path::Path::new(&format!("{root}/theme/art/x.png")),
            4,
            2,
        );
        write_png(
            std::path::Path::new(&format!("{root}/other/art/x.png")),
            6,
            2,
        );
        std::os::unix::fs::symlink(format!("{root}/other/sub"), format!("{root}/theme/link"))
            .unwrap();

        let get = |p: &str| TextureResource::get(p, false, false, true, true);
        let snes = get(&format!("{root}/theme/snes/../art/x.png"));
        let nes = get(&format!("{root}/theme/nes/../art/x.png"));
        let direct = get(&format!("{root}/theme/art/x.png"));
        assert!(Rc::ptr_eq(&snes, &nes));
        assert!(Rc::ptr_eq(&snes, &direct));
        // loaded from its first requester's path
        let path = snes.texture_data().unwrap().shared().path();
        assert_eq!(path, format!("{root}/theme/snes/../art/x.png"));
        // the tile flag still tells textures apart
        let tiled = TextureResource::get(
            &format!("{root}/theme/nes/../art/x.png"),
            true,
            false,
            true,
            true,
        );
        assert!(!Rc::ptr_eq(&snes, &tiled));

        // `link/..` is the link target's parent: another file
        let linked = get(&format!("{root}/theme/link/../art/x.png"));
        assert!(!Rc::ptr_eq(&snes, &linked));
        assert_eq!(linked.get_size(), Vec2i::new(6, 2));
        // a missing folder before `..`, `.` components: their own keys
        let missing = format!("{root}/theme/missing/../art/x.png");
        assert_eq!(map_key_path(&missing), missing);
        let dot = format!("{root}/theme/./snes/../art/x.png");
        assert_eq!(map_key_path(&dot), dot);
        assert_eq!(map_key_path(":/frame.png"), ":/frame.png");
        assert_eq!(map_key_path("a/../b.png"), "a/../b.png");
        assert_eq!(
            map_key_path(&format!("{root}/theme/snes/../../theme/art/x.png")),
            format!("{root}/theme/art/x.png")
        );
    }

    #[test]
    fn texture_map_drops_the_entries_of_dropped_textures() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let map_len = || TEXTURE_MAP.with(|m| m.borrow().len());
        let start = map_len();
        let kept = {
            let p = dir.path().join("kept.png");
            write_png(&p, 1, 1);
            TextureResource::get(p.to_str().unwrap(), false, false, true, true)
        };
        for i in 0..200 {
            let p = dir.path().join(format!("{i}.png"));
            write_png(&p, 1, 1);
            drop(TextureResource::get(
                p.to_str().unwrap(),
                false,
                false,
                true,
                true,
            ));
        }
        // bounded by the live textures, not by the files met
        assert!(map_len() < start + 16, "{}", map_len());
        // the live texture is still found
        let again = TextureResource::get(
            dir.path().join("kept.png").to_str().unwrap(),
            false,
            false,
            true,
            true,
        );
        assert!(Rc::ptr_eq(&kept, &again));
    }

    #[test]
    fn rasterize_at_sets_the_source_size_of_a_shared_bitmap() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("shared.png");
        write_png(&png, 4, 2);
        let a = TextureResource::get(png.to_str().unwrap(), false, false, true, true);
        let b = TextureResource::get(png.to_str().unwrap(), false, false, true, true);
        assert!(Rc::ptr_eq(&a, &b));
        // ES bug fixed: a 0x0 raster (a tiled image without a size) keeps
        // the file's size
        a.rasterize_at(0, 0);
        assert_eq!(b.get_source_image_size(), Vec2::new(4.0, 2.0));
        // ES quirk: one image sized 30x15 gives that size to the other
        // images showing the file (pixel-metadata's game list background
        // relies on it); the texture itself keeps the file's pixels
        a.rasterize_at(30, 15);
        assert_eq!(b.get_source_image_size(), Vec2::new(30.0, 15.0));
        assert_eq!(b.get_size(), Vec2i::new(4, 2));
        drop((a, b));

        // Batocera's rendering: the file's size stays
        crate::core::renderer::set_batocera_rendering(true);
        let png = dir.path().join("batocera.png");
        write_png(&png, 4, 2);
        let a = TextureResource::get(png.to_str().unwrap(), false, false, true, true);
        a.rasterize_at(30, 15);
        crate::core::renderer::set_batocera_rendering(false);
        assert_eq!(a.get_source_image_size(), Vec2::new(4.0, 2.0));
    }

    /// Batocera's option arrow (12.158 x 21.913): with Batocera's
    /// rendering an SVG rasterized larger keeps its aspect ratio (13.316
    /// wide at 24 px, not ES's whole 13); rasterized smaller, its size
    /// stays.
    #[test]
    fn batocera_svgs_keep_their_aspect_ratio() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let arrow = |name: &str| {
            let svg = dir.path().join(name);
            std::fs::write(
                &svg,
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="12.158" height="21.913"><path fill="#fff" d="M0 0h12v21H0z"/></svg>"##,
            )
            .unwrap();
            svg.to_str().unwrap().to_owned()
        };

        let es = TextureResource::get(&arrow("es.svg"), false, true, true, true);
        es.rasterize_at(13, 24);
        assert_eq!(es.get_source_image_size(), Vec2::new(13.0, 24.0));

        crate::core::renderer::set_batocera_rendering(true);
        let tex = TextureResource::get(&arrow("batocera.svg"), false, true, true, true);
        let initial = tex.get_source_image_size();
        assert!(
            (initial.x - 12.158).abs() < 1e-4 && initial.y == 21.913,
            "{initial:?}"
        );
        tex.rasterize_at(12, 22);
        assert_eq!(tex.get_source_image_size(), initial);
        tex.rasterize_at(13, 24);
        let size = tex.get_source_image_size();
        crate::core::renderer::set_batocera_rendering(false);
        assert_eq!(size.y, 24.0);
        assert!((size.x - 24.0 * 12.158 / 21.913).abs() < 1e-4, "{size:?}");
    }

    #[test]
    fn baked_variants_are_shared_and_counted() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("b.png");
        write_png(&png, 8, 4);
        let png = png.to_str().unwrap();
        let tex = TextureResource::get(png, false, false, true, true);
        let fx = ImageEffects {
            saturation: 0.0,
            ..ImageEffects::default()
        };
        let display = Vec2::new(8.0, 4.0);
        // not uploaded yet
        assert!(tex.baked(&fx, display).is_none());
        assert!(tex.bind());
        let before = get_total_mem_usage();
        let a = tex.baked(&fx, display).expect("loaded");
        let b = tex.baked(&fx, display).expect("loaded");
        assert!(Rc::ptr_eq(&a, &b));
        assert_eq!(a.size(), Vec2i::new(8, 4));
        assert_eq!(get_total_mem_usage(), before + 8 * 4 * 4);
        // no effect, no variant
        assert!(tex.baked(&ImageEffects::default(), display).is_none());
        drop((a, b));
        assert_eq!(get_total_mem_usage(), before);
    }

    /// An 8x4 PNG of distinct texels.
    fn write_varied_png(path: &std::path::Path) {
        let img = image::RgbaImage::from_fn(8, 4, |x, y| {
            image::Rgba([x as u8 * 30, y as u8 * 60, 7, 100 + x as u8])
        });
        img.save(path).unwrap();
    }

    /// The texels of a renderer texture held in RAM.
    fn texels(texture: &TextureRef) -> Vec<u32> {
        match &*texture.pixels() {
            Pixels::Rgba(p) => p.clone(),
            Pixels::Alpha(_) => unreachable!(),
        }
    }

    /// Binds `tex` until its (asynchronous) reload is done.
    fn bind_when_loaded(tex: &TextureResource) {
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || tex.bind()),
            "not reloaded"
        );
    }

    #[test]
    fn file_textures_are_reloaded_after_their_texels_are_released() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("released.png");
        write_varied_png(&png);
        let tex = TextureResource::get(png.to_str().unwrap(), false, false, true, true);
        assert!(tex.bind());
        let data = tex.texture_data().unwrap();
        let texture = data.texture().unwrap();
        let original = texels(&texture);
        let vram = get_total_mem_usage();
        assert_eq!(data.get_vram_usage(), 8 * 4 * 4);

        // a GPU backend uploaded it: the RAM copy goes
        texture.on_uploaded();
        assert!(texture.is_released());
        // the VRAM accounting (ES's: the GPU's copy) is unchanged
        assert_eq!(data.get_vram_usage(), 8 * 4 * 4);
        assert_eq!(get_total_mem_usage(), vram);
        assert_eq!(data.load_status(), LoadStatus::Loaded);
        drop(texture);

        // Window::deinit and init (a game launch): read again from the file
        assert!(tex.unload());
        assert_eq!(data.get_vram_usage(), 0);
        tex.reload();
        bind_when_loaded(&tex);
        let reloaded = data.texture().unwrap();
        assert!(!reloaded.is_released());
        assert_eq!(texels(&reloaded), original);
        assert_eq!(get_total_mem_usage(), vram);

        // and released again once uploaded
        reloaded.on_uploaded();
        assert!(reloaded.is_released());

        // evicted (MaxVRAM) and bound again: the same
        data.release_vram();
        data.release_ram();
        bind_when_loaded(&tex);
        assert_eq!(texels(&data.texture().unwrap()), original);
    }

    /// The return from a game (owner's decision of 2026-12-15): `reload`
    /// leaves the textures holding their own data for later; one is
    /// loaded when it is first bound, the others by the loader thread
    /// once the first frame asks for it; the pixels are those loaded
    /// before the game.
    #[test]
    fn owned_textures_reload_when_bound_or_in_the_background() {
        let _lock = crate::core::test_lock::lock();
        // (what an earlier test left)
        queue_reloads();
        let dir = tempfile::tempdir().unwrap();
        let pngs: Vec<String> = (0..3)
            .map(|i| {
                let png = dir.path().join(format!("owned{i}.png"));
                write_varied_png(&png);
                png.to_str().unwrap().to_owned()
            })
            .collect();
        let texs: Vec<_> = pngs
            .iter()
            .map(|p| TextureResource::get(p, false, false, false, true))
            .collect();
        let originals: Vec<_> = texs
            .iter()
            .map(|t| {
                assert!(t.bind());
                texels(&t.texture_data().unwrap().texture().unwrap())
            })
            .collect();
        let status = |t: &TextureResource| t.texture_data().unwrap().load_status();

        // Window::deinit and init: nothing read again yet
        for t in &texs {
            assert!(t.unload());
            t.reload();
            assert_eq!(status(t), LoadStatus::Loading);
        }
        assert!(reloads_waiting());

        // the first frame draws the first: loaded at once
        assert!(texs[0].bind());
        assert_eq!(status(&texs[0]), LoadStatus::Loaded);
        assert_eq!(
            texels(&texs[0].texture_data().unwrap().texture().unwrap()),
            originals[0]
        );
        assert_eq!(status(&texs[1]), LoadStatus::Loading);

        // launched again before the others loaded: left for later again
        assert!(texs[1].unload());
        texs[1].reload();
        assert_eq!(status(&texs[1]), LoadStatus::Loading);

        // after the frame: the others load in the background
        queue_reloads();
        assert!(!reloads_waiting());
        for (t, original) in texs.iter().zip(&originals).skip(1) {
            assert!(
                crate::test_support::wait_until(crate::test_support::WAIT, || {
                    status(t) == LoadStatus::Loaded
                }),
                "not reloaded"
            );
            assert!(t.bind());
            assert_eq!(
                &texels(&t.texture_data().unwrap().texture().unwrap()),
                original
            );
        }
    }

    #[test]
    fn released_texels_are_read_again_for_baked_effects() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("baked.png");
        write_varied_png(&png);
        let tex = TextureResource::get(png.to_str().unwrap(), false, false, true, true);
        let fx = ImageEffects {
            saturation: 0.0,
            ..ImageEffects::default()
        };
        let display = Vec2::new(8.0, 4.0);
        assert!(tex.bind());
        let texture = tex.texture_data().unwrap().texture().unwrap();
        let original = texels(&texture);
        let expected = tex.baked(&fx, display).expect("loaded");
        let expected = texels(expected.texture());
        // baked from: kept in RAM by a GPU backend
        texture.on_uploaded();
        assert!(!texture.is_released());

        // a texture first drawn without effects is released, then baked
        // (another image with effects): its texels come back from the file
        // once, and stay
        let other = dir.path().join("other.png");
        write_varied_png(&other);
        let tex = TextureResource::get(other.to_str().unwrap(), false, false, true, true);
        assert!(tex.bind());
        let texture = tex.texture_data().unwrap().texture().unwrap();
        texture.on_uploaded();
        assert!(texture.is_released());
        let baked = tex.baked(&fx, display).expect("restored");
        assert!(!texture.is_released());
        assert_eq!(texels(&texture), original);
        assert_eq!(texels(baked.texture()), expected);
        texture.on_uploaded();
        assert!(!texture.is_released());
    }

    #[test]
    fn pixels_given_in_memory_are_never_released() {
        let _lock = crate::core::test_lock::lock();
        let t = TextureResource::get("", false, false, true, true);
        t.init_from_pixels(&[9u8; 3 * 2 * 4], 3, 2);
        assert!(t.bind());
        let texture = t.texture_data().unwrap().texture().unwrap();
        // no file to come back from after an unload
        texture.on_uploaded();
        assert!(!texture.is_released());
    }

    #[test]
    fn empty_path_gives_an_owned_texture() {
        let _lock = crate::core::test_lock::lock();
        let t = TextureResource::get("", false, false, true, true);
        assert_eq!(t.get_size(), Vec2i::new(0, 0));
        t.init_from_pixels(&[9u8; 3 * 2 * 4], 3, 2);
        assert_eq!(t.get_size(), Vec2i::new(3, 2));
        assert!(TextureResource::get_total_texture_size() >= 24);
        let before = get_total_mem_usage();
        assert!(t.bind());
        assert_eq!(get_total_mem_usage(), before);
        // unload/reload through the IReloadable interface
        assert!(t.unload());
        assert!(!t.unload());
        assert_eq!(get_total_mem_usage(), before - 24);
    }

    #[test]
    fn rasterize_at_resizes_svg() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("b.svg");
        std::fs::write(
            &svg,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"4\"/>",
        )
        .unwrap();
        let t = TextureResource::get(svg.to_str().unwrap(), false, true, true, true);
        t.rasterize_at(30, 15);
        assert_eq!(t.get_source_image_size(), Vec2::new(30.0, 15.0));
        let data = t.texture_data().unwrap();
        // forceLoad: rasterized again right away at the new size.
        assert_eq!(data.load_status(), LoadStatus::Loaded);
        assert_eq!((data.width(), data.height()), (30, 15));
    }

    /// `AsyncImages`: Batocera's default with a `batocera` theme and on a
    /// Batocera installation, ES's synchronous loading for RetroPie themes
    /// elsewhere; a value set wins; the menu stores only a change.
    #[test]
    fn async_images_default_follows_the_theme_and_the_installation() {
        let _lock = crate::core::test_lock::lock();
        assert_eq!(settings::get_bool_stored("AsyncImages"), None);
        assert!(!async_images());
        renderer::set_batocera_rendering(true);
        assert!(async_images());
        renderer::set_batocera_rendering(false);
        crate::core::installation::set_batocera_for_test(true);
        assert!(async_images());

        // Batocera: off is stored, on again is the default
        set_async_images(false);
        assert_eq!(settings::get_bool_stored("AsyncImages"), Some(false));
        assert!(!async_images());
        set_async_images(true);
        assert_eq!(settings::get_bool_stored("AsyncImages"), None);
        assert!(async_images());

        // RetroPie theme elsewhere: on is stored (and saved), off again is
        // the default; leaving the state as it is stores nothing
        crate::core::installation::set_batocera_for_test(false);
        set_async_images(false);
        assert_eq!(settings::get_bool_stored("AsyncImages"), None);
        set_async_images(true);
        assert_eq!(settings::get_bool_stored("AsyncImages"), Some(true));
        assert!(async_images());
        renderer::set_batocera_rendering(true);
        assert!(async_images());
        renderer::set_batocera_rendering(false);
        set_async_images(false);
        assert_eq!(settings::get_bool_stored("AsyncImages"), None);
        assert!(!async_images());
    }

    /// `AsyncImages`: a texture left for its first draw reads nothing
    /// until it is requested; a blocking requester of the same file loads
    /// it at once (ES bug fixed: it got no size).
    #[test]
    fn on_draw_texture_loads_when_requested_or_needed_at_once() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let wait_loaded = |t: &TextureResource| {
            assert!(
                crate::test_support::wait_until(crate::test_support::WAIT, || t
                    .update_texture_size()),
                "not loaded"
            );
        };

        let a = dir.path().join("a.png");
        write_png(&a, 6, 4);
        let a = a.to_str().unwrap();
        let t = TextureResource::get_on_draw(a, false, None, 0);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.update_texture_size());
        assert_eq!(t.texture_data().unwrap().load_status(), LoadStatus::Loading);
        assert_eq!(t.get_size(), Vec2i::new(0, 0));
        t.request_load();
        wait_loaded(&t);
        assert_eq!(t.get_size(), Vec2i::new(6, 4));
        assert_eq!(t.get_source_image_size(), Vec2::new(6.0, 4.0));

        let b = dir.path().join("b.png");
        write_png(&b, 3, 5);
        let b = b.to_str().unwrap();
        let t = TextureResource::get_on_draw(b, false, None, 0);
        // another image asking for it loaded at first draw shares it
        let same = TextureResource::get_on_draw(b, false, None, 0);
        assert!(Rc::ptr_eq(&t, &same));
        assert_eq!(same.get_size(), Vec2i::new(0, 0));
        // a blocking requester loads it at once
        let blocking = TextureResource::get(b, false, false, true, true);
        assert!(Rc::ptr_eq(&t, &blocking));
        assert_eq!(blocking.get_size(), Vec2i::new(3, 5));
        assert!(t.update_texture_size());

        // an asynchronous requester (`setImageAsync`) queues it
        let c = dir.path().join("c.png");
        write_png(&c, 2, 2);
        let c = c.to_str().unwrap();
        let t = TextureResource::get_on_draw(c, false, None, 0);
        let queued = TextureResource::get(c, false, false, true, false);
        assert!(Rc::ptr_eq(&t, &queued));
        wait_loaded(&queued);
        assert_eq!(t.get_size(), Vec2i::new(2, 2));
    }

    #[test]
    fn async_texture_reports_size_when_loaded() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("c.png");
        write_png(&png, 5, 3);
        let t = TextureResource::get(png.to_str().unwrap(), false, false, true, false);
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || t.update_texture_size()),
            "not loaded"
        );
        assert_eq!(t.get_size(), Vec2i::new(5, 3));

        let missing = TextureResource::get("/nonexistent/x.png", false, false, true, false);
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || missing
                .update_texture_size()),
            "not failed"
        );
        assert_eq!(missing.get_size(), Vec2i::new(0, 0));
        // Failed textures bind the blank texture.
        assert!(!missing.bind());
    }

    #[test]
    fn resident_svg_rasters_are_counted_and_evicted_first() {
        let _lock = crate::core::test_lock::lock();
        svg_cache::clear();
        let a = TextureResource::get(":/option_arrow.svg", false, false, true, true);
        let raster = 36 * 64 * 4;
        assert_eq!(a.get_size(), Vec2i::new(36, 64));
        assert_eq!(svg_cache::mem_usage(), raster);
        // ES quirk: SVG textures are not deduplicated, but the second one
        // reads and rasterizes nothing
        let b = TextureResource::get(":/option_arrow.svg", false, false, true, true);
        assert!(!Rc::ptr_eq(&a, &b));
        assert_eq!(svg_cache::len(), 1);
        let total = get_total_mem_usage();
        assert_eq!(svg_cache::mem_usage(), raster);

        // a budget just below the total: dropping the resident rasters is
        // enough, no texture is evicted
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("new.png");
        write_png(&p, 1, 1);
        let new = Rc::new(TextureData::new(false));
        new.init_from_path(p.to_str().unwrap());
        with_manager(|m| m.load_within(&new, true, total));
        assert_eq!(svg_cache::mem_usage(), 0);
        for t in [&a, &b] {
            assert_eq!(t.texture_data().unwrap().load_status(), LoadStatus::Loaded);
        }
        assert_eq!(get_total_mem_usage(), total - raster);
        assert_eq!(new.load_status(), LoadStatus::Loaded);
    }

    #[test]
    fn eviction_order_protects_recently_bound_textures() {
        let _lock = crate::core::test_lock::lock();
        svg_cache::clear();
        let dir = tempfile::tempdir().unwrap();
        // Four 16x16 textures of 1 KiB each, loaded and uploaded.
        let textures: Vec<_> = (0..4)
            .map(|i| {
                let p = dir.path().join(format!("e{i}.png"));
                write_png(&p, 16, 16);
                let t = TextureResource::get(p.to_str().unwrap(), false, false, true, true);
                assert!(t.bind());
                t
            })
            .collect();
        let data: Vec<_> = textures.iter().map(|t| t.texture_data().unwrap()).collect();
        let loaded = |d: &Rc<TextureData>| d.load_status() == LoadStatus::Loaded;
        let base = get_total_mem_usage() - 4 * 1024;

        // Most recently used: 3, 2, 1, 0. Advance two generations so none is
        // protected, then rebind 1 (protected: current generation).
        with_manager(|m| {
            m.next_bind_generation();
            m.next_bind_generation();
        });
        assert!(textures[1].bind());
        assert_eq!(
            with_manager(TextureDataManager::keys_by_recency)[..4],
            [
                textures[1].key(),
                textures[3].key(),
                textures[2].key(),
                textures[0].key()
            ]
        );

        let p = dir.path().join("new.png");
        write_png(&p, 16, 16);
        let new = Rc::new(TextureData::new(false));
        new.init_from_path(p.to_str().unwrap());

        // Budget for two textures: pass 1 evicts the least recently used
        // unprotected ones (0 then 2) and stops.
        with_manager(|m| m.load_within(&new, true, base + 2 * 1024 + 1));
        assert!(!loaded(&data[0]));
        assert!(!loaded(&data[2]));
        assert!(loaded(&data[1]));
        assert!(loaded(&data[3]));
        assert!(loaded(&new));

        // Budget below the protected working set: pass 1 frees 3, pass 2
        // evicts the protected texture 1 as well.
        let newer = Rc::new(TextureData::new(false));
        newer.init_from_path(p.to_str().unwrap());
        with_manager(|m| m.load_within(&newer, true, base + 1));
        assert!(!loaded(&data[3]));
        assert!(!loaded(&data[1]));
        assert!(loaded(&newer));

        // A zero budget means unlimited: nothing is evicted.
        with_manager(|m| m.load_within(&data[0], true, 0));
        assert!(loaded(&data[0]));
        assert!(loaded(&new));
        assert!(loaded(&newer));
    }
}
