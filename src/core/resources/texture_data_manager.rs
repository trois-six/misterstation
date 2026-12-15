//! Port of `es-core/src/resources/TextureDataManager.{h,cpp}`.
//!
//! This class manages the loading and unloading of textures
//!
//! When textures are added, the texture data is just stored as-is. The
//! texture data should only have been constructed and not loaded for this to
//! work correctly. When the get() function is called it indicates that a
//! texture wants to be used so at this point the texture data is loaded (via
//! a call to load()).
//!
//! Once the load is complete (which may not be on the first call to get() if
//! the data is loaded in a background thread) then the get() function call
//! uploadAndBind() to upload to VRAM if necessary and bind the texture.
//!
//! ES keys the textures by `TextureResource*` and keeps them in a
//! most-recently-used-first `std::list` with an iterator map. Here the key is
//! the resource's id, and the list is an intrusive doubly linked list over a
//! slab of nodes: moving an entry to the front (every bind) is `O(1)` and
//! allocation-free, and the eviction walks it from the back, ES's reverse
//! list walk.
//!
//! The [`TextureLoader`] thread only sees the `Send` half of each texture
//! ([`TextureDataShared`]).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use super::texture_data::{self, LoadStatus, TextureData, TextureDataShared, svg_cache};
use super::texture_resource;
use crate::app::mister::compositor;
use crate::core::settings;

/// Identity of a `TextureResource` (ES uses its address).
pub type TextureKey = u64;

/// The queue state guarded by `TextureLoader::mMutex`.
#[derive(Default)]
struct LoaderQueue {
    /// `mTextureDataQ`: front is loaded first.
    queue: VecDeque<Arc<TextureDataShared>>,
    exit: bool,
}

impl LoaderQueue {
    fn position(&self, texture_data: &Arc<TextureDataShared>) -> Option<usize> {
        self.queue.iter().position(|t| Arc::ptr_eq(t, texture_data))
    }

    /// Removes `texture_data` if queued (`mTextureDataLookup` + erase).
    fn remove(&mut self, texture_data: &Arc<TextureDataShared>) {
        if let Some(i) = self.position(texture_data) {
            self.queue.remove(i);
        }
    }

    /// Moves or inserts `texture_data` at the front of the queue.
    fn push_front(&mut self, texture_data: &Arc<TextureDataShared>) {
        // Remove it from the queue if it is already there
        self.remove(texture_data);

        // Put it on the start of the queue as we want the newly requested
        // textures to load first
        self.queue.push_front(texture_data.clone());
    }
}

struct LoaderShared {
    queue: Mutex<LoaderQueue>,
    event: Condvar,
}

impl LoaderShared {
    fn lock(&self) -> MutexGuard<'_, LoaderQueue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Loads `data` with `load` on the loader thread.
///
/// ES bug fixed: an exception while loading ended ES's loader thread, and
/// with it every later asynchronous load. A panic marks this texture as
/// failed instead, and the thread goes on (when panics unwind: release
/// builds abort on panic).
fn load_guarded(data: &TextureDataShared, load: impl FnOnce(&TextureDataShared) -> bool) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(data)));
    if result.is_err() {
        log::error!("Texture loading failed unexpectedly");
        data.set_load_failed();
    }
}

/// `class TextureLoader`: decodes queued textures on a background thread.
pub struct TextureLoader {
    shared: Arc<LoaderShared>,
    thread: Option<JoinHandle<()>>,
}

impl TextureLoader {
    /// `TextureLoader()`: starts the thread.
    pub fn new() -> Self {
        let shared = Arc::new(LoaderShared {
            queue: Mutex::new(LoaderQueue::default()),
            event: Condvar::new(),
        });
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("TextureLoader".into())
            .spawn(move || Self::thread_proc(&thread_shared))
            .map_err(|e| log::error!("Could not start the texture loader thread: {e}"))
            .ok();
        TextureLoader { shared, thread }
    }

    /// `threadProc`.
    fn thread_proc(shared: &LoaderShared) {
        loop {
            let mut texture_data;
            {
                // Wait for an event to say there is something in the queue.
                // Deviation: ES waits unconditionally and can miss a
                // notification sent before the thread first waits (harmless
                // with ES's manager built at startup, but this one is created
                // lazily right before its first load); waiting only while the
                // queue is empty cannot.
                let mut queue = shared.lock();
                while queue.queue.is_empty() && !queue.exit {
                    // Not in ES: nothing to decode, the large pictures
                    // decoded are made resident in MiSTer's menu core ahead
                    // until a decode comes (its rasterizer only; one atomic
                    // load otherwise)
                    if compositor::ahead_pending() {
                        drop(queue);
                        compositor::write_ahead_jobs(&|| {
                            let queue = shared.lock();
                            !queue.queue.is_empty() || queue.exit
                        });
                        queue = shared.lock();
                        continue;
                    }
                    queue = shared
                        .event
                        .wait(queue)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                if queue.exit {
                    return;
                }
                texture_data = queue.queue.pop_front();
            }
            // Queue has been released here but we might have a texture to
            // process
            while let Some(data) = texture_data {
                load_guarded(&data, TextureDataShared::load);
                // Not in ES: a large picture made resident ahead in MiSTer's
                // menu core (its rasterizer only)
                let _ = texture_data::upload_ahead(&data);
                // Not in ES: the main loop draws the image now, even when
                // it waits for events (power saver modes); with Batocera's
                // `AsyncImages` most images load here. One atomic swap
                // per load when nothing waits.
                crate::core::power_saver::push_refresh_event();

                // See if there is another item in the queue
                texture_data = shared.lock().queue.pop_front();
            }
        }
    }

    /// Not in ES: wakes the thread up, to write the decodes handed over to
    /// MiSTer's menu core ahead when it has nothing to decode.
    fn wake(&self) {
        self.shared.event.notify_one();
    }

    /// `load`: queue `texture_data` at the front.
    pub fn load(&self, texture_data: &Arc<TextureDataShared>) {
        // Make sure it's not already loaded and hasn't permanently failed
        if texture_data.load_status() == LoadStatus::Loading {
            self.shared.lock().push_front(texture_data);
            self.shared.event.notify_one();
        }
    }

    /// `remove`: just remove it from the queue so we don't attempt to load
    /// it.
    pub fn remove(&self, texture_data: &Arc<TextureDataShared>) {
        self.shared.lock().remove(texture_data);
    }

    /// `getQueueSize`: the amount of video memory that will be used once all
    /// textures in the queue are loaded. Only count textures whose dimensions
    /// are already known: calling width()/height() on an unloaded texture
    /// triggers a synchronous load() which blocks the main thread.
    pub fn get_queue_size(&self) -> usize {
        let mut mem = 0;
        let queue = self.shared.lock();
        for tex in &queue.queue {
            if tex.load_status() == LoadStatus::Loaded {
                // reduced by OptimizeVRAM
                mem += tex.texel_bytes();
            }
        }
        mem
    }
}

impl Default for TextureLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TextureLoader {
    /// `~TextureLoader`.
    fn drop(&mut self) {
        // Clear the queue and signal exit atomically under the mutex so there
        // is no race with the background thread's wait.
        {
            let mut queue = self.shared.lock();
            queue.queue.clear();
            queue.exit = true;
        }
        self.shared.event.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// No node (`std::list::end()`).
const NIL: u32 = u32::MAX;

/// A node of ES's `mTextures` list.
struct Node {
    #[cfg(test)]
    key: TextureKey,
    data: Option<Rc<TextureData>>,
    /// Towards the front (more recently used).
    prev: u32,
    /// Towards the back (less recently used).
    next: u32,
}

/// Hasher for [`TextureKey`]s: sequential ids, so a multiplication spreads
/// them over the table (SipHash's DoS resistance buys nothing here and costs
/// a hundred instructions per bind).
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(b)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// `mTextures` + `mTextureLookup`: ES's most-recently-used-first
/// `std::list` with its iterator map. The list is intrusive, in a slab of
/// nodes recycled through a free list, so moving a texture to the front
/// (every `bind`) touches four links and allocates nothing; the slab and
/// the lookup only grow when more textures are alive than ever before.
struct Textures {
    lookup: HashMap<TextureKey, u32, BuildHasherDefault<KeyHasher>>,
    nodes: Vec<Node>,
    free: Vec<u32>,
    /// ES's `mTextures.front()`: the most recently used.
    head: u32,
    /// ES's `mTextures.back()`: the least recently used.
    tail: u32,
}

impl Default for Textures {
    fn default() -> Self {
        Textures {
            lookup: HashMap::default(),
            nodes: Vec::new(),
            free: Vec::new(),
            head: NIL,
            tail: NIL,
        }
    }
}

impl Textures {
    fn unlink(&mut self, slot: u32) {
        let (prev, next) = {
            let n = &self.nodes[slot as usize];
            (n.prev, n.next)
        };
        match prev {
            NIL => self.head = next,
            p => self.nodes[p as usize].next = next,
        }
        match next {
            NIL => self.tail = prev,
            n => self.nodes[n as usize].prev = prev,
        }
    }

    fn link_front(&mut self, slot: u32) {
        let old = self.head;
        {
            let n = &mut self.nodes[slot as usize];
            n.prev = NIL;
            n.next = old;
        }
        match old {
            NIL => self.tail = slot,
            o => self.nodes[o as usize].prev = slot,
        }
        self.head = slot;
    }

    /// `push_front` + lookup update (an existing entry is replaced and
    /// moved).
    fn push_front(&mut self, key: TextureKey, data: Rc<TextureData>) {
        if let Some(&slot) = self.lookup.get(&key) {
            self.nodes[slot as usize].data = Some(data);
            self.move_to_front(slot);
            return;
        }
        let node = Node {
            #[cfg(test)]
            key,
            data: Some(data),
            prev: NIL,
            next: NIL,
        };
        let slot = match self.free.pop() {
            Some(slot) => {
                self.nodes[slot as usize] = node;
                slot
            }
            None => {
                self.nodes.push(node);
                (self.nodes.len() - 1) as u32
            }
        };
        self.lookup.insert(key, slot);
        self.link_front(slot);
    }

    fn move_to_front(&mut self, slot: u32) {
        if self.head != slot {
            self.unlink(slot);
            self.link_front(slot);
        }
    }

    /// The texture of `key`, moved to the front.
    fn touch(&mut self, key: TextureKey) -> Option<Rc<TextureData>> {
        let slot = *self.lookup.get(&key)?;
        self.move_to_front(slot);
        self.nodes[slot as usize].data.clone()
    }

    /// The texture of `key`, left where it is.
    fn peek(&self, key: TextureKey) -> Option<Rc<TextureData>> {
        let slot = *self.lookup.get(&key)?;
        self.nodes[slot as usize].data.clone()
    }

    fn remove(&mut self, key: TextureKey) -> Option<Rc<TextureData>> {
        let slot = self.lookup.remove(&key)?;
        self.unlink(slot);
        self.free.push(slot);
        self.nodes[slot as usize].data.take()
    }

    /// The textures from the back (least recently used) to the front: ES's
    /// reverse list walk.
    fn iter_from_back(&self) -> impl Iterator<Item = &Node> {
        std::iter::successors(
            (self.tail != NIL).then(|| &self.nodes[self.tail as usize]),
            |n| (n.prev != NIL).then(|| &self.nodes[n.prev as usize]),
        )
    }

    /// The textures from the front (most recently used) to the back.
    fn iter_from_front(&self) -> impl Iterator<Item = &Node> {
        std::iter::successors(
            (self.head != NIL).then(|| &self.nodes[self.head as usize]),
            |n| (n.next != NIL).then(|| &self.nodes[n.next as usize]),
        )
    }

    /// The live textures, in no particular order.
    fn values(&self) -> impl Iterator<Item = &Rc<TextureData>> {
        self.nodes.iter().filter_map(|n| n.data.as_ref())
    }
}

/// `MaxVRAM` (in MiB) in bytes, as `load` reads it: `(size_t)MaxVRAM *
/// 1024 * 1024`.
///
/// ES bug fixed: the product wraps on 32-bit targets (the DE10-Nano) from
/// 4096 MiB (`--max-vram 4096` gave 0 bytes: every texture evicted at
/// once, 4100 gave 4 MiB); it saturates at the address space's size. A
/// negative value is 0, as before.
pub(crate) fn max_vram_bytes(max_vram: i32) -> usize {
    usize::try_from(max_vram)
        .unwrap_or(0)
        .saturating_mul(1024 * 1024)
}

/// `class TextureDataManager`.
pub struct TextureDataManager {
    textures: RefCell<Textures>,
    blank: Rc<TextureData>,
    loader: TextureLoader,
    bind_generation: Cell<u64>,
}

impl TextureDataManager {
    /// `TextureDataManager()`: builds the blank checkerboard and starts the
    /// loader.
    pub fn new() -> Self {
        let mut data = [0u8; 5 * 5 * 4];
        let blank = Rc::new(TextureData::new(false));
        for i in 0..(5 * 5) {
            let v = ((i % 2) * 255) as u8;
            data[i * 4] = v;
            data[i * 4 + 1] = v;
            data[i * 4 + 2] = v;
            data[i * 4 + 3] = 0;
        }
        blank.init_from_rgba(&data, 5, 5);
        TextureDataManager {
            textures: RefCell::new(Textures::default()),
            blank,
            loader: TextureLoader::new(),
            bind_generation: Cell::new(1),
        }
    }

    /// `add`.
    pub fn add(&self, key: TextureKey, tiled: bool) -> Rc<TextureData> {
        self.remove(key);
        let data = Rc::new(TextureData::new(tiled));
        self.textures.borrow_mut().push_front(key, data.clone());
        data
    }

    /// `remove`: the texturedata being removed may be loading in a different
    /// thread. However it will be referenced by a smart pointer so we only
    /// need to remove it from our array and it will be deleted when the
    /// other thread has finished with it
    pub fn remove(&self, key: TextureKey) {
        // Find the entry in the list
        let removed = self.textures.borrow_mut().remove(key);
        if let Some(data) = removed {
            // Cancel any pending async load for this texture
            self.loader.remove(data.shared());
        }
    }

    /// `get`: moves the texture to the front of the list and makes sure it is
    /// loaded or queued for loading (`enable_loading`, ES's default `true`).
    pub fn get(&self, key: TextureKey, enable_loading: bool) -> Option<Rc<TextureData>> {
        // If it's in the cache then we want to remove it from it's current
        // location and move it to the top
        let tex = {
            // Put it at the top
            self.textures.borrow_mut().touch(key)?
        };

        // Make sure it's loaded or queued for loading.
        // Skip textures whose load previously failed (e.g. file not found) so
        // we don't keep re-queuing them every frame they are rendered.
        if enable_loading && tex.load_status() == LoadStatus::Loading {
            self.load(&tex, false);
        }
        Some(tex)
    }

    /// Batocera's `cancelAsync`: the texture of `key` leaves the loading
    /// queue (it is loaded again when it is drawn).
    pub fn cancel_async(&self, key: TextureKey) {
        if let Some(data) = self.peek(key) {
            self.loader.remove(data.shared());
        }
    }

    /// The texture of `key` without making it the most recently used nor
    /// loading it (not in ES: `OptimizeVRAM`'s draw bounds).
    pub fn peek(&self, key: TextureKey) -> Option<Rc<TextureData>> {
        self.textures.borrow().peek(key)
    }

    /// `bind`: binds the texture, or the blank texture when it isn't ready.
    pub fn bind(&self, key: TextureKey) -> bool {
        let tex = self.get(key, true);
        let bound = tex.as_ref().is_some_and(|t| t.upload_and_bind());
        if !bound {
            self.blank.upload_and_bind();
        } else if let Some(tex) = tex {
            // Stamp this texture as bound this generation so the eviction
            // loop in load() won't kick it out and cause it to flicker on the
            // next frame.
            tex.set_bind_generation(self.bind_generation.get());
        }
        bound
    }

    /// Not in ES (MiSTer's menu core, once its rasterizer answered): the
    /// decodes held as texels, not made into textures yet (the pictures
    /// decoded ahead of the frames, before the first motion), are handed
    /// over to be made resident in the core's memory ahead, by the loader's
    /// thread (see `texture_data::upload_ahead`).
    pub fn upload_held_ahead(&self) {
        // the most recently used first, as many as wait at most
        let textures = self.textures.borrow();
        let mut handed = 0;
        for node in textures.iter_from_front() {
            if handed == compositor::AHEAD_JOBS {
                break;
            }
            if let Some(data) = &node.data
                && texture_data::upload_ahead(data.shared())
            {
                handed += 1;
            }
        }
        if handed > 0 {
            self.loader.wake();
        }
    }

    /// `getTotalSize`: the total size of all textures managed by this
    /// object, loaded and unloaded, in bytes.
    pub fn get_total_size(&self) -> usize {
        let mut total = 0;
        for data in self.textures.borrow().values() {
            // Only count textures whose dimensions are known — calling
            // width()/height() on an unloaded texture triggers a synchronous
            // load().
            if data.load_status() == LoadStatus::Loaded {
                // reduced by OptimizeVRAM
                total += data.shared().texel_bytes();
            }
        }
        total
    }

    /// `getCommittedSize`: the total size of all committed textures (in
    /// VRAM) in bytes.
    pub fn get_committed_size(&self) -> usize {
        self.textures
            .borrow()
            .values()
            .map(|data| data.get_vram_usage())
            .sum()
    }

    /// `getQueueSize`: the total size of all load-pending textures in the
    /// queue - these will be committed to VRAM as the queue is processed.
    pub fn get_queue_size(&self) -> usize {
        self.loader.get_queue_size()
    }

    /// Not in ES: a texture this manager does not manage (a non-dynamic
    /// one an image defers, see `TextureResource::get_deferred`) is
    /// loaded by the loader thread, queued at the front unless loaded. No
    /// room is made for it: ES loads non-dynamic textures whatever
    /// `MaxVRAM` says.
    pub fn queue(&self, tex: &TextureData) {
        self.loader.load(tex.shared());
    }

    /// Not in ES: a texture queued by [`TextureDataManager::queue`] leaves
    /// the loader thread's queue (it is loaded on the main thread).
    pub fn unqueue(&self, tex: &TextureData) {
        self.loader.remove(tex.shared());
    }

    /// `load`: load a texture, freeing resources as necessary to make space.
    pub fn load(&self, tex: &Rc<TextureData>, block: bool) {
        // See if it's already loaded or has permanently failed
        if tex.load_status() != LoadStatus::Loading {
            return;
        }
        // Not loaded. Make sure there is room
        self.load_within(tex, block, max_vram_bytes(settings::get_int("MaxVRAM")));
    }

    /// [`TextureDataManager::load`] with the `MaxVRAM` budget in bytes.
    pub(crate) fn load_within(&self, tex: &Rc<TextureData>, block: bool, max_texture: usize) {
        if tex.load_status() != LoadStatus::Loading {
            return;
        }

        // if max_texture is 0, then texture memory should be considered
        // unlimited
        if max_texture > 0 {
            // Two-pass eviction. Pass 1 protects textures that were rendered
            // in the current or previous bind generation — evicting them
            // would cause flickering since they will be re-bound (and
            // immediately re-loaded) on the very next frame. Pass 2 is a
            // fallback that ignores the protection if we still don't have
            // enough budget after pass 1, so we never deadlock if the
            // on-screen working set genuinely exceeds MaxVRAM.
            let generation = self.bind_generation.get();
            let protect_gen = if generation > 0 { generation - 1 } else { 0 };
            let mut size = texture_resource::get_total_mem_usage();
            // The resident resource SVG rasters (not in ES) go first: ES's
            // eviction then runs on the same total as ES's.
            if size >= max_texture {
                size = size.saturating_sub(svg_cache::clear());
            }
            // so do the software renderer's free large blocks (not in ES)
            if size >= max_texture {
                size = size.saturating_sub(crate::core::renderer::software::blocks::clear());
            }
            size = self.evict_pass(size, max_texture, Some(protect_gen));
            // Pass 2: if still over budget, evict on-screen textures too.
            // Rare (only when the working set itself is bigger than MaxVRAM),
            // but necessary to avoid runaway memory growth.
            if size >= max_texture {
                self.evict_pass(size, max_texture, None);
            }
        }
        if !block {
            self.loader.load(tex.shared());
        } else {
            // Not in ES (Batocera's `mLoader->remove`): a texture still
            // queued, loaded here, is not decoded again by the loader
            self.loader.remove(tex.shared());
            tex.load();
        }
    }

    /// One eviction pass from the least recently used texture; returns the
    /// new total memory usage.
    fn evict_pass(&self, mut size: usize, max_texture: usize, protect_gen: Option<u64>) -> usize {
        // Releasing data never touches the list, so it stays borrowed (shared)
        // for the walk; get_total_mem_usage() only borrows it shared too.
        let textures = self.textures.borrow();
        for node in textures.iter_from_back() {
            if size < max_texture {
                break;
            }
            let Some(data) = &node.data else { continue };
            // Only evict textures that actually have data in RAM or VRAM.
            // Evicting a LOADING texture frees no memory and cancels its
            // pending background load — which then gets immediately
            // re-queued on the next bind(), triggering another eviction
            // cycle.
            if data.load_status() != LoadStatus::Loaded {
                continue;
            }
            if protect_gen.is_some_and(|g| data.bind_generation() >= g) {
                continue;
            }
            data.release_vram();
            data.release_ram();
            size = texture_resource::get_total_mem_usage();
        }
        size
    }

    /// `nextBindGeneration`: advance the bind-generation counter. Called
    /// once per rendered frame so the eviction logic in load() can tell which
    /// textures were drawn recently and avoid evicting them.
    pub fn next_bind_generation(&self) {
        self.bind_generation.set(self.bind_generation.get() + 1);
    }

    /// Keys from the most to the least recently used (ES's list order).
    #[cfg(test)]
    pub fn keys_by_recency(&self) -> Vec<TextureKey> {
        let textures = self.textures.borrow();
        let mut keys: Vec<_> = textures.iter_from_back().map(|n| n.key).collect();
        keys.reverse();
        keys
    }
}

impl Default for TextureDataManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Arc<TextureDataShared> {
        Arc::new(TextureDataShared::default())
    }

    /// ES bug fixed (Q-9): `MaxVRAM` in bytes saturates instead of
    /// wrapping on 32-bit targets.
    #[test]
    fn max_vram_in_bytes_does_not_wrap() {
        assert_eq!(max_vram_bytes(80), 80 << 20);
        assert_eq!(max_vram_bytes(0), 0);
        assert_eq!(max_vram_bytes(-5), 0);
        // 4 GiB: usize::MAX on 32-bit targets, where it wrapped to 0
        let exact = |mib: u64| (mib << 20).min(usize::MAX as u64);
        assert_eq!(max_vram_bytes(4096) as u64, exact(4096));
        assert_eq!(max_vram_bytes(i32::MAX) as u64, exact(i32::MAX as u64));
        assert!(max_vram_bytes(4100) >= max_vram_bytes(4096));
    }

    #[test]
    fn a_panic_while_loading_fails_the_texture() {
        // ES bug fixed: the loader thread survives
        let data = shared();
        load_guarded(&data, |_| panic!("decoder bug"));
        assert_eq!(data.load_status(), LoadStatus::Failed);
        let data = shared();
        load_guarded(&data, |_| false);
        assert_eq!(data.load_status(), LoadStatus::Loading);
    }

    #[test]
    fn queue_puts_newest_request_first() {
        let (a, b, c) = (shared(), shared(), shared());
        let mut q = LoaderQueue::default();
        q.push_front(&a);
        q.push_front(&b);
        q.push_front(&c);
        q.push_front(&a);
        let order: Vec<_> = q.queue.iter().cloned().collect();
        assert!(Arc::ptr_eq(&order[0], &a));
        assert!(Arc::ptr_eq(&order[1], &c));
        assert!(Arc::ptr_eq(&order[2], &b));
        assert_eq!(order.len(), 3);
        q.remove(&c);
        q.remove(&c);
        assert_eq!(q.queue.len(), 2);
    }

    #[test]
    fn loader_thread_loads_queued_textures() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.svg");
        std::fs::write(
            &path,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"4\"/>",
        )
        .unwrap();
        let loader = TextureLoader::new();
        let tex = TextureData::new(false);
        tex.init_from_path(path.to_str().unwrap());
        let missing = TextureData::new(false);
        missing.init_from_path("/nonexistent.png");
        loader.load(tex.shared());
        loader.load(missing.shared());
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                tex.load_status() != LoadStatus::Loading
                    && missing.load_status() != LoadStatus::Loading
            }),
            "still loading"
        );
        assert_eq!(tex.load_status(), LoadStatus::Loaded);
        assert_eq!(missing.load_status(), LoadStatus::Failed);
        assert_eq!((tex.width(), tex.height()), (8, 4));
        // Loaded or failed textures are not queued again.
        loader.load(tex.shared());
        assert_eq!(loader.shared.lock().queue.len(), 0);
        assert_eq!(loader.get_queue_size(), 0);
    }

    #[test]
    fn get_moves_to_front_and_remove_forgets() {
        let m = TextureDataManager::new();
        m.add(1, false);
        m.add(2, false);
        m.add(3, true);
        assert_eq!(m.keys_by_recency(), vec![3, 2, 1]);
        assert!(m.get(1, false).is_some());
        assert_eq!(m.keys_by_recency(), vec![1, 3, 2]);
        assert!(m.get(3, false).unwrap().tiled());
        m.remove(3);
        assert!(m.get(3, false).is_none());
        assert_eq!(m.keys_by_recency(), vec![1, 2]);
        // add() replaces an existing entry.
        let old = m.get(2, false).unwrap();
        let new = m.add(2, true);
        assert!(!Rc::ptr_eq(&old, &new));
        assert_eq!(m.keys_by_recency(), vec![2, 1]);
    }

    /// ES's `std::list` + lookup, as a plain most-recently-used-first list.
    #[derive(Default)]
    struct ModelList(Vec<TextureKey>);

    impl ModelList {
        fn push_front(&mut self, key: TextureKey) {
            self.0.retain(|&k| k != key);
            self.0.insert(0, key);
        }
        fn touch(&mut self, key: TextureKey) -> bool {
            let found = self.0.contains(&key);
            if found {
                self.push_front(key);
            }
            found
        }
        fn remove(&mut self, key: TextureKey) -> bool {
            let found = self.0.contains(&key);
            self.0.retain(|&k| k != key);
            found
        }
    }

    #[test]
    fn intrusive_list_keeps_es_list_order() {
        let mut list = Textures::default();
        let mut model = ModelList::default();
        let data = Rc::new(TextureData::new(false));
        // a deterministic pseudo-random walk of adds, touches and removes
        let mut seed = 0x1234_5678_u32;
        for _ in 0..5000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let key = u64::from(seed >> 28);
            match (seed >> 8) % 4 {
                0 => {
                    list.push_front(key, data.clone());
                    model.push_front(key);
                }
                1 => assert_eq!(list.remove(key).is_some(), model.remove(key)),
                _ => assert_eq!(list.touch(key).is_some(), model.touch(key)),
            }
            let mut back: Vec<_> = list.iter_from_back().map(|n| n.key).collect();
            back.reverse();
            assert_eq!(back, model.0);
            assert_eq!(list.values().count(), model.0.len());
        }
    }

    #[test]
    fn moving_to_the_front_allocates_nothing() {
        let mut list = Textures::default();
        let data = Rc::new(TextureData::new(false));
        for key in 0..64 {
            list.push_front(key, data.clone());
        }
        list.remove(10);
        list.push_front(10, data.clone());
        let capacity = (
            list.nodes.capacity(),
            list.free.capacity(),
            list.lookup.capacity(),
        );
        for i in 0..10_000u64 {
            assert!(list.touch((i * 7) % 64).is_some());
        }
        // replacing and recycling reuse the same storage
        list.remove(3);
        list.push_front(3, data.clone());
        assert_eq!(
            (
                list.nodes.capacity(),
                list.free.capacity(),
                list.lookup.capacity()
            ),
            capacity
        );
        assert_eq!(list.nodes.len(), 64);
    }

    #[test]
    fn bind_falls_back_to_blank() {
        let m = TextureDataManager::new();
        assert!(!m.bind(42));
        assert_eq!(m.blank.load_status(), LoadStatus::Loaded);
        let tex = m.blank.texture().unwrap();
        assert_eq!((tex.width(), tex.height()), (5, 5));
        let d = m.add(7, false);
        d.init_from_rgba(&[0u8; 4], 1, 1);
        m.next_bind_generation();
        assert!(m.bind(7));
        assert_eq!(d.bind_generation(), 2);
        assert_eq!(m.get_total_size(), 4);
        assert_eq!(m.get_committed_size(), 4);
    }
}
