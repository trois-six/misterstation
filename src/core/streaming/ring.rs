//! The decoded sound between the music thread and the audio device: 4 s of
//! 44.1 kHz stereo (705 KB, allocated while a stream plays).
//!
//! The device never waits: with too little sound ([`START`]) it plays
//! silence until there is enough again. The music thread waits when the
//! buffer is full, until a second of it was played: it wakes about once a
//! second, not at every chunk.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use crate::core::audio::music::MUSIC_RATE;

const SECOND: usize = MUSIC_RATE as usize * 2;
/// Samples held.
const CAPACITY: usize = 4 * SECOND;
/// Samples needed to start, and to start again after an underrun.
const START: usize = SECOND * 3 / 2;
/// Marks held: a hostile stream changing its title all the time only
/// loses titles.
const MAX_MARKS: usize = 64;

/// Something that happens when the sound after it is heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    /// The track of this index starts (or goes on, from this position in
    /// milliseconds, after a reconnection).
    Track { index: usize, position_ms: u64 },
    /// The radio's title.
    Title(String),
}

struct State {
    samples: VecDeque<i16>,
    /// Samples played and received since the start.
    played: u64,
    pushed: u64,
    marks: VecDeque<(u64, Mark)>,
    /// Silence until [`START`] samples are there.
    buffering: bool,
    /// Counts the [`Ring::flush`]es: a push begun before one is refused.
    generation: u64,
    closed: bool,
}

pub struct Ring {
    state: Mutex<State>,
    space: Condvar,
}

/// What [`Ring::fill`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filled {
    /// Samples written.
    pub samples: usize,
    /// A mark was reached: see [`Ring::take_marks`].
    pub mark: bool,
}

impl Default for Ring {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                samples: VecDeque::with_capacity(CAPACITY),
                played: 0,
                pushed: 0,
                marks: VecDeque::with_capacity(MAX_MARKS),
                buffering: true,
                generation: 0,
                closed: false,
            }),
            space: Condvar::new(),
        }
    }
}

impl Ring {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fills the device's chunk (audio thread): never waits for the
    /// music thread but for the copy of a few samples.
    pub fn fill(&self, out: &mut [i16]) -> Filled {
        let mut s = self.lock();
        if s.buffering {
            if s.samples.len() < START {
                return Filled {
                    samples: 0,
                    mark: false,
                };
            }
            s.buffering = false;
        }
        let n = out.len().min(s.samples.len());
        let (a, b) = s.samples.as_slices();
        let first = n.min(a.len());
        out[..first].copy_from_slice(&a[..first]);
        out[first..n].copy_from_slice(&b[..n - first]);
        s.samples.drain(..n);
        let before = s.played;
        s.played += n as u64;
        let played = s.played;
        let mark = s.marks.iter().any(|(at, _)| (before..played).contains(at));
        if n < out.len() {
            s.buffering = true;
        }
        let wake = s.samples.len() + SECOND <= CAPACITY;
        drop(s);
        if wake {
            self.space.notify_one();
        }
        Filled { samples: n, mark }
    }

    /// The marks reached, with the samples played since each.
    pub fn take_marks(&self) -> Vec<(u64, Mark)> {
        let mut s = self.lock();
        let played = s.played;
        let n = s.marks.iter().take_while(|(at, _)| *at < played).count();
        s.marks.drain(..n).collect()
    }

    /// Samples played since the start.
    pub fn played(&self) -> u64 {
        self.lock().played
    }

    /// Whether the device plays silence for want of sound.
    pub fn buffering(&self) -> bool {
        self.lock().buffering
    }

    pub fn generation(&self) -> u64 {
        self.lock().generation
    }

    /// Adds sound (music thread), waiting while the buffer is full.
    /// Returns false when it was flushed since `generation`, or closed.
    pub fn push(&self, generation: u64, mut samples: &[i16]) -> bool {
        let mut s = self.lock();
        while !samples.is_empty() {
            if s.samples.len() >= CAPACITY {
                s = self
                    .space
                    .wait_while(s, |s| {
                        s.samples.len() + SECOND > CAPACITY
                            && s.generation == generation
                            && !s.closed
                    })
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if s.closed || s.generation != generation {
                return false;
            }
            let n = samples.len().min(CAPACITY - s.samples.len());
            s.samples.extend(&samples[..n]);
            s.pushed += n as u64;
            samples = &samples[n..];
        }
        true
    }

    /// Marks the sound pushed next.
    pub fn mark(&self, generation: u64, mark: Mark) {
        let mut s = self.lock();
        if s.generation == generation && s.marks.len() < MAX_MARKS {
            let at = s.pushed;
            s.marks.push_back((at, mark));
        }
    }

    /// Whether enough sound is there to start.
    pub fn ready(&self) -> bool {
        let s = self.lock();
        s.samples.len() >= START
    }

    /// Drops the sound not played yet (the user changed the track).
    pub fn flush(&self) {
        let mut s = self.lock();
        s.generation += 1;
        s.samples.clear();
        s.marks.clear();
        s.pushed = s.played;
        s.buffering = true;
        drop(s);
        self.space.notify_one();
    }

    /// Ends the music thread's wait for good, and frees the sound.
    pub fn close(&self) {
        let mut s = self.lock();
        s.closed = true;
        s.marks.clear();
        let samples = std::mem::take(&mut s.samples);
        drop(s);
        drop(samples);
        self.space.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn sound_starts_once_buffered_and_marks_follow_it() {
        let ring = Ring::default();
        let g = ring.generation();
        let mut out = [7i16; 8];
        let nothing = Filled {
            samples: 0,
            mark: false,
        };
        assert_eq!(ring.fill(&mut out), nothing);
        ring.mark(g, Mark::Title("a".into()));
        assert!(ring.push(g, &vec![1; START - 1]));
        assert_eq!(ring.fill(&mut out), nothing);
        assert!(!ring.ready());
        ring.mark(g, Mark::Title("b".into()));
        assert!(ring.push(g, &[2]));
        assert!(ring.ready());
        assert_eq!(
            ring.fill(&mut out),
            Filled {
                samples: 8,
                mark: true
            }
        );
        assert_eq!(out, [1; 8]);
        assert_eq!(ring.take_marks(), [(0, Mark::Title("a".into()))]);
        assert!(ring.take_marks().is_empty());

        // the end: silence again until refilled
        let mut rest = vec![0; START];
        assert_eq!(
            ring.fill(&mut rest),
            Filled {
                samples: START - 8,
                mark: true
            }
        );
        assert_eq!(rest[START - 9], 2);
        assert!(ring.buffering());
        assert!(ring.push(g, &[3]));
        assert_eq!(ring.fill(&mut out), nothing);
    }

    #[test]
    fn a_full_buffer_waits_and_a_flush_or_a_close_frees_the_thread() {
        let ring = Arc::new(Ring::default());
        let g = ring.generation();
        let push = |ring: &Arc<Ring>, g| {
            let ring = ring.clone();
            std::thread::spawn(move || ring.push(g, &vec![1; CAPACITY + 10]))
        };
        let thread = push(&ring, g);
        while !ring.ready() {
            std::thread::yield_now();
        }
        ring.flush();
        assert!(!thread.join().unwrap());
        assert!(!ring.push(g, &[1]), "an old generation");
        let thread = push(&ring, ring.generation());
        let mut second = vec![0; SECOND];
        while !thread.is_finished() {
            ring.fill(&mut second);
            std::thread::yield_now();
        }
        assert!(thread.join().unwrap());
        let thread = push(&ring, ring.generation());
        ring.close();
        assert!(!thread.join().unwrap());
        // bounded marks
        let ring = Ring::default();
        for _ in 0..MAX_MARKS + 5 {
            ring.mark(0, Mark::Title(String::new()));
        }
        assert_eq!(ring.lock().marks.len(), MAX_MARKS);
    }
}
