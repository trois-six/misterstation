//! The sectors of a disc being served: a bounded cache filled ahead of
//! the reader by a prefetch thread, in front of a slow drive.
//!
//! Main reads a CD image sector by sector in its main loop while the core
//! runs; a USB drive takes 100-250 ms to seek and a few milliseconds a
//! sector once there. So after each request the next [`AHEAD`] sectors
//! are read by the prefetch thread (sequential reads, the drive's fast
//! case) into a direct-mapped cache of [`SLOTS`] sectors (4.6 MiB,
//! allocated when the disc is served, freed after), and a request the
//! cache misses is read at once, the prefetch thread yielding the drive
//! to it. The drive is capped at 4x while served (quieter, and what disc
//! providers measured as smooth), and set back to its fastest after.
//!
//! A read that fails is tried [`ATTEMPTS`] times; in a mode transition
//! ([`Layout::in_transition`]) it reads as silence, elsewhere it fails
//! (`EIO`). After a failure the next read first checks that the disc in
//! the drive is still this one (its table of contents): a different disc
//! (a swap with the lid open) is never served as this one, every read
//! fails instead, as a console's with its lid open.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use super::drive::{Sector, SectorReader};
use super::layout::Layout;
use crate::core::sys::cdrom::RAW_SECTOR;

/// The cache's sectors.
pub const SLOTS: usize = 2048;
/// The sectors read ahead of the last request (1.7 s at the 1x speed
/// of audio; 0.4 s for the drive at 4x).
pub const AHEAD: u32 = 128;
/// The tries of a sector.
pub const ATTEMPTS: u32 = 3;
/// The drive's speed while served.
pub const SERVE_SPEED: u16 = 4;

/// An empty slot's tag.
const EMPTY: u32 = u32::MAX;

struct Slots {
    tags: Vec<u32>,
    data: Vec<u8>,
}

/// What the prefetch thread reads next.
struct Window {
    next: u32,
    end: u32,
    stop: bool,
}

/// A served disc's sectors (see the module docs).
pub struct SectorCache {
    layout: Layout,
    reader: Mutex<Box<dyn SectorReader>>,
    slots: Mutex<Slots>,
    window: Mutex<Window>,
    wake: Condvar,
    /// Requests waiting for the drive (the prefetch thread yields).
    demand: AtomicUsize,
    /// A read failed: check the disc before the next one.
    suspect: AtomicBool,
    /// Another disc is in the drive: every read fails.
    gone: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SectorCache {
    /// The cache of the disc `layout` describes, read through `reader`
    /// (capped at [`SERVE_SPEED`]).
    pub fn new(mut reader: Box<dyn SectorReader>, layout: Layout) -> Self {
        reader.set_speed(SERVE_SPEED);
        Self {
            layout,
            reader: Mutex::new(reader),
            slots: Mutex::new(Slots {
                tags: vec![EMPTY; SLOTS],
                data: vec![0; SLOTS * RAW_SECTOR],
            }),
            window: Mutex::new(Window {
                next: 0,
                end: 0,
                stop: false,
            }),
            wake: Condvar::new(),
            demand: AtomicUsize::new(0),
            suspect: AtomicBool::new(false),
            gone: AtomicBool::new(false),
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Copies sector `lba` from the cache into `out`, if it is there.
    fn cached(&self, lba: u32, out: &mut [u8]) -> bool {
        let slots = lock(&self.slots);
        let slot = lba as usize % SLOTS;
        if slots.tags[slot] != lba {
            return false;
        }
        let at = slot * RAW_SECTOR;
        out.copy_from_slice(&slots.data[at..at + out.len()]);
        true
    }

    fn store(&self, lba: u32, sector: &Sector) {
        let mut slots = lock(&self.slots);
        let slot = lba as usize % SLOTS;
        slots.tags[slot] = lba;
        let at = slot * RAW_SECTOR;
        slots.data[at..at + RAW_SECTOR].copy_from_slice(sector);
    }

    /// Reads sector `lba` from the drive, `attempts` times at most (the
    /// drive's lock held).
    fn read_disc(
        &self,
        reader: &mut dyn SectorReader,
        lba: u32,
        out: &mut Sector,
        attempts: u32,
    ) -> io::Result<()> {
        let eio = || io::Error::from_raw_os_error(libc::EIO);
        if self.gone.load(Ordering::Acquire) {
            return Err(eio());
        }
        if self.suspect.swap(false, Ordering::AcqRel) && !reader.same_disc(&self.layout) {
            log::warn!("Physical disc: the disc in the drive changed, the game reads fail");
            self.gone.store(true, Ordering::Release);
            return Err(eio());
        }
        let mut last = eio();
        for _ in 0..attempts {
            match reader.read_sector(lba, out) {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        if self.layout.in_transition(lba) {
            out.fill(0);
            return Ok(());
        }
        self.suspect.store(true, Ordering::Release);
        Err(last)
    }

    /// Sector `lba` for a request: from the cache, else from the drive.
    ///
    /// # Errors
    ///
    /// The sector cannot be read (see the module docs).
    pub fn read(&self, lba: u32, out: &mut Sector) -> io::Result<()> {
        if self.cached(lba, out) {
            return Ok(());
        }
        self.demand.fetch_add(1, Ordering::AcqRel);
        let result = {
            let mut reader = lock(&self.reader);
            self.read_disc(&mut **reader, lba, out, ATTEMPTS)
        };
        self.demand.fetch_sub(1, Ordering::AcqRel);
        self.wake.notify_all();
        result?;
        self.store(lba, out);
        Ok(())
    }

    /// The reader is at `lba`: the prefetch thread reads the next
    /// [`AHEAD`] sectors (keeping its place when already in them).
    pub fn ahead_of(&self, lba: u32) {
        let end = lba.saturating_add(AHEAD).min(self.layout.leadout);
        let mut w = lock(&self.window);
        if !(lba..end).contains(&w.next) || w.end < lba {
            w.next = lba;
        }
        w.end = end;
        drop(w);
        self.wake.notify_all();
    }

    /// The prefetch thread's loop, until [`Self::stop`].
    pub fn prefetch(&self) {
        let mut sector: Box<Sector> = Box::new([0; RAW_SECTOR]);
        loop {
            let lba = {
                let mut w = lock(&self.window);
                loop {
                    if w.stop {
                        return;
                    }
                    if w.next < w.end && self.demand.load(Ordering::Acquire) == 0 {
                        break w.next;
                    }
                    w = self.wake.wait(w).unwrap_or_else(PoisonError::into_inner);
                }
            };
            let mut probe = [0u8; 1];
            let ok = self.cached(lba, &mut probe) || {
                let mut reader = lock(&self.reader);
                // a request came meanwhile: it goes first
                if self.demand.load(Ordering::Acquire) > 0 {
                    continue;
                }
                let read = self.read_disc(&mut **reader, lba, &mut sector, 1);
                drop(reader);
                read.is_ok() && {
                    self.store(lba, &sector);
                    true
                }
            };
            let mut w = lock(&self.window);
            if w.next == lba {
                if ok {
                    w.next += 1;
                } else {
                    // the request that needs it will try again
                    w.end = lba;
                }
            }
        }
    }

    /// Ends [`Self::prefetch`]; the drive goes back to its fastest speed.
    pub fn stop(&self) {
        lock(&self.window).stop = true;
        self.wake.notify_all();
        lock(&self.reader).set_speed(0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::super::drive::tests::MemoryDisc;
    use super::super::layout::TrackMode;
    use super::*;

    fn disc(n: u32) -> MemoryDisc {
        MemoryDisc {
            sectors: (0..n).map(|i| [(i % 251) as u8; RAW_SECTOR]).collect(),
            reads: 0,
            bad: vec![],
        }
    }

    /// A reader sharing its counters with the test.
    struct Shared(Arc<Mutex<MemoryDisc>>, Arc<AtomicBool>);

    impl SectorReader for Shared {
        fn read_sector(&mut self, lba: u32, out: &mut Sector) -> io::Result<()> {
            lock(&self.0).read_sector(lba, out)
        }

        fn same_disc(&mut self, _: &Layout) -> bool {
            !self.1.load(Ordering::Acquire)
        }
    }

    fn cache(
        n: u32,
        layout: Layout,
    ) -> (Arc<SectorCache>, Arc<Mutex<MemoryDisc>>, Arc<AtomicBool>) {
        let memory = Arc::new(Mutex::new(disc(n)));
        let swapped = Arc::new(AtomicBool::new(false));
        let cache = SectorCache::new(Box::new(Shared(memory.clone(), swapped.clone())), layout);
        (Arc::new(cache), memory, swapped)
    }

    #[test]
    fn requests_are_cached_and_read_ahead() {
        let layout = Layout::new(&[(1, 0, TrackMode::Mode1)], 1000).unwrap();
        let (cache, memory, _) = cache(1000, layout);
        let worker = {
            let cache = cache.clone();
            std::thread::spawn(move || cache.prefetch())
        };
        let mut s = [0u8; RAW_SECTOR];
        cache.read(10, &mut s).unwrap();
        assert_eq!(s[0], 10);
        cache.ahead_of(11);
        // the prefetch thread reads 11..139
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while lock(&memory).reads < 1 + AHEAD as usize {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let reads = lock(&memory).reads;
        for lba in 11..11 + AHEAD {
            cache.read(lba, &mut s).unwrap();
            assert_eq!(s[0], (lba % 251) as u8);
        }
        assert_eq!(lock(&memory).reads, reads);
        // past the lead-out: nothing
        cache.ahead_of(999);
        cache.read(999, &mut s).unwrap();
        assert!(cache.read(1000, &mut s).is_err());
        cache.stop();
        worker.join().unwrap();
        assert_eq!(cache.layout().leadout, 1000);
    }

    #[test]
    fn failed_reads_and_swapped_discs() {
        let layout = Layout::new(
            &[(1, 0, TrackMode::Mode1), (2, 500, TrackMode::Audio)],
            1000,
        )
        .unwrap();
        let (cache, memory, swapped) = cache(1000, layout);
        lock(&memory).bad = vec![20, 400];
        let mut s = [1u8; RAW_SECTOR];
        // tried three times, then EIO
        assert!(cache.read(20, &mut s).is_err());
        assert_eq!(lock(&memory).reads, ATTEMPTS as usize);
        // in the transition before the audio track: silence
        cache
            .read(400, &mut s)
            .unwrap_or_else(|_| panic!("transition"));
        assert!(s.iter().all(|&b| b == 0) || lock(&memory).bad.contains(&400));
        // the same disc: reads go on
        cache.read(21, &mut s).unwrap();
        // another disc after a failure: every read fails
        assert!(cache.read(20, &mut s).is_err());
        swapped.store(true, Ordering::Release);
        assert!(cache.read(22, &mut s).is_err());
        assert!(cache.read(23, &mut s).is_err());
        // what was cached before stays readable
        cache.read(21, &mut s).unwrap();
    }
}
