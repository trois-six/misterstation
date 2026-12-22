//! The music thread: streams a playlist, one track after another, decoded
//! into a [`Ring`] the audio device empties.
//!
//! One thread while a stream plays, none otherwise. It asks for the tracks,
//! then for each opens the stream, decodes it at its own pace (it sleeps
//! while the ring is full) and goes to the next. What happens is posted to
//! the UI thread ([`Event`]), which never waits for it: stopping closes
//! the connection and lets the thread end by itself.
//!
//! Failures are bounded:
//!
//! * a stream that drops while playing is opened again once (again only
//!   after [`RECONNECT_AFTER`] of music); if that fails for want of a
//!   network, the player gives up;
//! * a track that does not play is skipped, [`MAX_FAILURES`] in a row at
//!   most ([`MAX_OFFLINE`] that do not answer);
//! * having given up, it tries nothing by itself: the user does.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use log::{info, warn};

use super::codec::{self, Input, Kind, Opened};
use super::icy::{IcyReader, Titles};
use super::net::{Client, Request, Result, StreamError};
use super::provider::{self, Track};
use super::ring::{Mark, Ring};
use super::{Event, Service};
use crate::core::audio::music::{MUSIC_RATE, MusicStream};
use crate::core::window::UiThread;

/// The music played before another reconnection is allowed.
const RECONNECT_AFTER: u64 = 60;
/// Tracks failing in a row before giving up.
const MAX_FAILURES: usize = 5;
/// Tracks not answering in a row before giving up.
const MAX_OFFLINE: usize = 3;
/// The seconds of music after which a track counts as played.
const PLAYED: u64 = 3;
/// How long the network may take to come up at start.
const NETWORK_WAIT: u32 = 20;
/// A playlist file may point to another one.
const MAX_MOVES: usize = 3;
/// The music thread gives way to the interface, not to the background
/// loaders (the ring covers 4 s of delay).
const NICE: i32 = 5;

/// What is played.
#[derive(Clone)]
pub struct Queue {
    pub service: Service,
    pub playlist: String,
    /// The tracks, once known.
    pub tracks: Option<Arc<Vec<Track>>>,
    /// The track played first.
    pub index: usize,
    /// Leave the network the time to come up (the first music after the
    /// start).
    pub wait_for_network: bool,
}

/// What the UI thread and the music thread share.
struct Shared {
    client: Arc<Client>,
    ring: Arc<Ring>,
    jump: Mutex<Option<usize>>,
}

/// A playing stream, held by the UI thread; dropping it ends the music
/// thread.
pub struct Session {
    shared: Arc<Shared>,
}

impl Session {
    /// Starts the music thread.
    pub fn start(id: u64, queue: Queue, ui: UiThread) -> std::io::Result<Self> {
        Self::start_with(id, queue, ui, Client::new())
    }

    fn start_with(
        id: u64,
        queue: Queue,
        ui: UiThread,
        client: Arc<Client>,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            client,
            ring: Arc::default(),
            jump: Mutex::new(None),
        });
        let worker = Worker {
            shared: shared.clone(),
            post: Box::new(move |event| ui.post(move || super::on_event(id, event))),
            queue,
            ready: false,
        };
        std::thread::Builder::new()
            .name("music-stream".to_owned())
            // the decoders keep little on the stack
            .stack_size(512 * 1024)
            .spawn(move || worker.run())?;
        Ok(Self { shared })
    }

    pub fn ring(&self) -> &Arc<Ring> {
        &self.shared.ring
    }

    /// Plays the track `index` now.
    pub fn jump(&self, index: usize) {
        *self
            .shared
            .jump
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(index);
        self.shared.ring.flush();
        self.shared.client.interrupt();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.ring.close();
        self.shared.client.close();
    }
}

struct Worker {
    shared: Arc<Shared>,
    post: Box<dyn Fn(Event) + Send>,
    queue: Queue,
    /// [`Event::Ready`] was sent.
    ready: bool,
}

/// How a track ended.
enum End {
    /// At its end.
    Played,
    /// The user asked for another one, or stopped.
    Interrupted,
}

impl Worker {
    fn run(mut self) {
        #[cfg(target_os = "linux")]
        let _ = rustix::process::setpriority_process(None, NICE);
        match self.play() {
            Ok(()) | Err(StreamError::Interrupted) => {}
            Err(e) => {
                warn!("{}: {e}", self.queue.service.name());
                (self.post)(Event::Failed(e));
            }
        }
    }

    fn play(&mut self) -> Result<()> {
        if self.queue.wait_for_network {
            for _ in 0..NETWORK_WAIT {
                if has_network() {
                    break;
                }
                self.shared.client.wait(Duration::from_secs(1))?;
            }
        }
        let service = self.queue.service;
        let tracks = if let Some(tracks) = &self.queue.tracks {
            tracks.clone()
        } else {
            let list = provider::tracks(service, &self.shared.client, &self.queue.playlist)?;
            let tracks = Arc::new(list);
            info!("{}: {} tracks", service.name(), tracks.len());
            (self.post)(Event::Tracks(tracks.clone()));
            tracks
        };
        if tracks.is_empty() {
            return Err(StreamError::NothingToPlay);
        }

        let mut index = self.queue.index % tracks.len();
        let (mut failures, mut offline) = (0, 0);
        loop {
            let generation = self.shared.ring.generation();
            if let Some(jump) = self.take_jump() {
                index = jump % tracks.len();
                (failures, offline) = (0, 0);
            }
            let mut attempt = Attempt {
                index,
                generation,
                samples: 0,
            };
            match self.play_track(&tracks[index], &mut attempt) {
                Ok(End::Played) if attempt.seconds() >= PLAYED => (failures, offline) = (0, 0),
                // nothing in it: a playlist of such tracks must not spin
                Ok(End::Played) => failures += 1,
                Ok(End::Interrupted) | Err(StreamError::Interrupted) => {
                    // stopped, else a jump
                    self.shared.client.wait(Duration::ZERO)?;
                    continue;
                }
                Err(e) => {
                    warn!("{}: \"{}\": {e}", service.name(), tracks[index].title);
                    // the network, or the account: no other track will do
                    if attempt.samples > 0 && matches!(e, StreamError::Offline(_))
                        || !tracks[index].live
                            && matches!(
                                e,
                                StreamError::NotLinked
                                    | StreamError::Unauthorized
                                    | StreamError::Clock
                                    | StreamError::Certificate
                            )
                    {
                        return Err(e);
                    }
                    failures += 1;
                    if matches!(e, StreamError::Offline(_)) {
                        offline += 1;
                    } else {
                        offline = 0;
                    }
                    if failures >= MAX_FAILURES.min(tracks.len()) || offline >= MAX_OFFLINE {
                        return Err(e);
                    }
                }
            }
            if failures >= MAX_FAILURES {
                return Err(StreamError::NothingToPlay);
            }
            index = (index + 1) % tracks.len();
        }
    }

    fn take_jump(&self) -> Option<usize> {
        self.shared
            .jump
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Plays a track, reopening its stream once when it drops.
    fn play_track(&mut self, track: &Track, attempt: &mut Attempt) -> Result<End> {
        let mut from = 0;
        // the music decoded when the stream was last opened again
        let mut reopened: Option<u64> = None;
        loop {
            let before = attempt.samples;
            let dropped = match self.play_stream(track, from, attempt) {
                Ok(Stream::Ended) if !track.live => return Ok(End::Played),
                Ok(Stream::Interrupted) => return Ok(End::Interrupted),
                // a radio has no end
                Ok(Stream::Ended) => Dropped {
                    why: "end of the stream".to_owned(),
                    resume: Some(0),
                },
                Ok(Stream::Dropped(dropped)) => dropped,
                Err(e) => return Err(e),
            };
            let allowed = reopened
                .is_none_or(|at| attempt.samples - at >= RECONNECT_AFTER * SAMPLES_PER_SECOND);
            let Some(resume) = dropped
                .resume
                .filter(|_| allowed && attempt.samples > before)
            else {
                return Err(StreamError::Offline(dropped.why));
            };
            info!("Stream dropped ({}): one more try", dropped.why);
            reopened = Some(attempt.samples);
            from = resume;
        }
    }

    /// Opens the stream of `track` from the byte `from` and decodes it.
    fn play_stream(&mut self, track: &Track, from: u64, attempt: &mut Attempt) -> Result<Stream> {
        let client = self.shared.client.clone();
        let ring = self.shared.ring.clone();
        let titles = Titles::default();
        let mut request = provider::stream(self.queue.service, track)?;
        let mut moves = 0;
        let (decoder, kind, state) = loop {
            let body = client.open(&request, from)?;
            // the server starts again from the beginning: not the music
            // already heard
            if from > 0 && !body.partial {
                return Ok(Stream::Dropped(Dropped {
                    why: "the stream cannot be resumed".to_owned(),
                    resume: None,
                }));
            }
            let state = body.reader.state();
            let reader = IcyReader::new(body.reader, body.icy_metaint, titles.clone());
            let input = Input::new(Box::new(reader));
            match codec::open(input, &body.content_type, &titles)? {
                Opened::Audio(decoder, kind) => break (decoder, kind, state),
                Opened::Moved(url) => {
                    moves += 1;
                    if moves > MAX_MOVES {
                        return Err(StreamError::BadReply("too many playlists".to_owned()));
                    }
                    // (another server: none of the account's headers)
                    request = Request::get(url);
                }
            }
        };
        let mut music = MusicStream::from_decoder(decoder).map_err(StreamError::Unsupported)?;

        let generation = attempt.generation;
        ring.mark(
            generation,
            Mark::Track {
                index: attempt.index,
                position_ms: attempt.samples * 1000 / SAMPLES_PER_SECOND,
            },
        );
        let mut chunk = [0i16; 4096];
        loop {
            let n = music.fill(&mut chunk);
            if let Some(title) = titles.take() {
                ring.mark(generation, Mark::Title(title));
            }
            if !ring.push(generation, &chunk[..n]) {
                return Ok(Stream::Interrupted);
            }
            attempt.samples += n as u64;
            if !self.ready && ring.ready() {
                self.ready = true;
                (self.post)(Event::Ready);
            }
            if n == chunk.len() {
                continue;
            }
            client.wait(Duration::ZERO)?;
            if ring.generation() != generation {
                return Ok(Stream::Interrupted);
            }
            return Ok(match state.error() {
                None => Stream::Ended,
                Some(why) => Stream::Dropped(Dropped {
                    why,
                    // the formats whose frames stand alone
                    resume: if track.live {
                        Some(0)
                    } else if matches!(kind, Kind::Mp3 | Kind::Aac) {
                        Some(from + state.bytes())
                    } else {
                        None
                    },
                }),
            });
        }
    }
}

const SAMPLES_PER_SECOND: u64 = MUSIC_RATE as u64 * 2;

/// A track being played.
struct Attempt {
    index: usize,
    generation: u64,
    /// Samples decoded.
    samples: u64,
}

impl Attempt {
    fn seconds(&self) -> u64 {
        self.samples / SAMPLES_PER_SECOND
    }
}

struct Dropped {
    why: String,
    /// The byte to go on from.
    resume: Option<u64>,
}

enum Stream {
    Ended,
    Dropped(Dropped),
    Interrupted,
}

/// Whether an interface other than the loopback has an address.
fn has_network() -> bool {
    #[cfg(target_os = "linux")]
    if let Ok(list) = crate::core::sys::ifaddrs::list() {
        return list.iter().any(|i| match i.addr {
            std::net::IpAddr::V4(a) => !a.is_loopback() && !a.is_link_local(),
            std::net::IpAddr::V6(a) => !a.is_loopback() && !a.is_unicast_link_local(),
        });
    }
    true
}

#[cfg(test)]
mod tests;
