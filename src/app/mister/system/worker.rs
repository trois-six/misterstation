//! The per-menu worker of the system menus.
//!
//! A system GUI that needs I/O (sockets, slow file systems, daemons)
//! creates one [`Worker`] when it is pushed and drops it when it is popped.
//! The worker thread runs the body the GUI gave it. The body sleeps in
//! [`WorkerContext::wait`], a `poll(2)` on its event sources plus the
//! worker's stop `eventfd`; it never polls on a timer. Results go to a
//! one-value slot ([`WorkerContext::post`], latest value wins) that the
//! GUI reads with [`Worker::take`] in its `update()`, the pattern of
//! `HttpReq`'s result slot.
//!
//! Dropping the worker (or [`Worker::stop`]) writes the `eventfd`, so the
//! body's next `wait` returns [`Ready::Stop`]; the body returns, closing
//! the fds it owns, and the thread is joined. Bodies must therefore only
//! block in `wait` (or in calls bounded in time).
//!
//! Cost while a menu is open: one thread with a [`STACK_SIZE`] stack, one
//! `eventfd`, the body's own fds, no CPU while nothing happens. Nothing at
//! all when no system menu is open.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

/// Stack of a worker thread (the default would be 2 MiB of address space,
/// committed on use).
pub const STACK_SIZE: usize = 64 * 1024;

/// The most event sources one [`WorkerContext::wait`] takes (besides the
/// stop `eventfd`); the `pollfd` array stays on the stack.
pub const MAX_SOURCES: usize = 7;

/// Called after each [`WorkerContext::post`], from the worker thread:
/// menus pass a function that wakes the main loop (e.g. pushes an event
/// from another thread) so a result shows even when the loop is sleeping
/// in power-saver standby.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// What [`WorkerContext::wait`] returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    /// The worker is being stopped: the body must return.
    Stop,
    /// Bit `i` is set when source `i` has events (`revents != 0`,
    /// including `POLLERR`/`POLLHUP`).
    Sources(u8),
    /// The timeout given to [`WorkerContext::wait_timeout`] expired.
    Timeout,
}

impl Ready {
    /// Whether source `index` is ready.
    pub fn is_ready(self, index: usize) -> bool {
        matches!(self, Ready::Sources(mask) if index < 8 && mask & (1 << index) != 0)
    }
}

/// An event source: a file descriptor and the `poll(2)` events to wait for
/// (`POLLIN` for sockets, `POLLPRI` for `/proc/self/mounts`...).
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub fd: BorrowedFd<'a>,
    pub events: i16,
}

impl<'a> Source<'a> {
    /// Waits for `POLLIN`.
    pub fn readable(fd: BorrowedFd<'a>) -> Self {
        Self {
            fd,
            events: libc::POLLIN,
        }
    }

    /// Waits for `POLLPRI` (`/proc/self/mounts` changes).
    pub fn priority(fd: BorrowedFd<'a>) -> Self {
        Self {
            fd,
            events: libc::POLLPRI,
        }
    }
}

/// The non-blocking `eventfd` that stops a worker.
struct StopFd {
    fd: OwnedFd,
    stopped: AtomicBool,
}

impl StopFd {
    fn new() -> io::Result<Self> {
        // SAFETY: plain system call; the result is checked.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            // SAFETY: `fd` is a new descriptor owned by nobody else.
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            stopped: AtomicBool::new(false),
        })
    }

    fn signal(&self) {
        self.stopped.store(true, Ordering::Release);
        let one: u64 = 1;
        // SAFETY: writes 8 bytes from a valid u64 to an eventfd.
        let _ = unsafe {
            libc::write(
                self.fd.as_raw_fd(),
                (&one as *const u64).cast(),
                size_of::<u64>(),
            )
        };
    }
}

struct Shared<T> {
    slot: Mutex<Option<T>>,
    waker: Option<Waker>,
}

/// What the body of a worker gets.
pub struct WorkerContext<T> {
    stop: Arc<StopFd>,
    shared: Arc<Shared<T>>,
}

impl<T> WorkerContext<T> {
    /// Whether the worker is being stopped.
    pub fn stopped(&self) -> bool {
        self.stop.stopped.load(Ordering::Acquire)
    }

    /// Sleeps until a source is ready or the worker is stopped. At most
    /// [`MAX_SOURCES`] sources.
    pub fn wait(&self, sources: &[Source<'_>]) -> io::Result<Ready> {
        self.wait_timeout(sources, -1)
    }

    /// Like [`wait`](Self::wait), giving up after `timeout_ms`
    /// milliseconds (`-1`: never). Only for bounded operations (a daemon
    /// reply, a connect); the menus never poll on a timer.
    pub fn wait_timeout(&self, sources: &[Source<'_>], timeout_ms: i32) -> io::Result<Ready> {
        if sources.len() > MAX_SOURCES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too many worker event sources",
            ));
        }
        let mut fds = [libc::pollfd {
            fd: -1,
            events: 0,
            revents: 0,
        }; MAX_SOURCES + 1];
        fds[0] = libc::pollfd {
            fd: self.stop.fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        for (pfd, source) in fds[1..].iter_mut().zip(sources) {
            pfd.fd = source.fd.as_raw_fd();
            pfd.events = source.events;
        }
        let n = sources.len() + 1;
        loop {
            if self.stopped() {
                return Ok(Ready::Stop);
            }
            // SAFETY: `fds[..n]` is a valid array of pollfd.
            let r = unsafe { libc::poll(fds.as_mut_ptr(), n as libc::nfds_t, timeout_ms) };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if r == 0 {
                return Ok(Ready::Timeout);
            }
            if fds[0].revents != 0 || self.stopped() {
                return Ok(Ready::Stop);
            }
            let mut mask = 0u8;
            for (i, pfd) in fds[1..n].iter().enumerate() {
                if pfd.revents != 0 {
                    mask |= 1 << i;
                }
            }
            return Ok(Ready::Sources(mask));
        }
    }

    /// Hands a result to the GUI (replacing one it has not taken yet) and
    /// wakes the main loop.
    pub fn post(&self, value: T) {
        *self
            .shared
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(value);
        if let Some(waker) = &self.shared.waker {
            waker();
        }
    }
}

/// A worker thread owned by a system GUI. See the module documentation.
pub struct Worker<T: Send + 'static> {
    stop: Arc<StopFd>,
    shared: Arc<Shared<T>>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Worker<T> {
    /// Starts a worker named `misterstation-<name>` running `body`.
    pub fn spawn<F>(name: &str, waker: Option<Waker>, body: F) -> io::Result<Self>
    where
        F: FnOnce(&WorkerContext<T>) + Send + 'static,
    {
        let stop = Arc::new(StopFd::new()?);
        let shared = Arc::new(Shared {
            slot: Mutex::new(None),
            waker,
        });
        let ctx = WorkerContext {
            stop: Arc::clone(&stop),
            shared: Arc::clone(&shared),
        };
        let thread = std::thread::Builder::new()
            .name(format!("misterstation-{name}"))
            .stack_size(STACK_SIZE)
            .spawn(move || body(&ctx))?;
        Ok(Self {
            stop,
            shared,
            thread: Some(thread),
        })
    }

    /// The latest result posted since the last call, if any.
    pub fn take(&self) -> Option<T> {
        self.shared
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Whether the body has returned.
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Stops the worker and waits for its body to return.
    pub fn stop(mut self) {
        self.shutdown();
    }

    /// Stops the worker without waiting: the body's next `wait` returns
    /// [`Ready::Stop`] and it finishes on its own thread. The thread's
    /// handle, for whoever must know when it is done (`None` if already
    /// stopped); dropping the worker afterwards waits for nothing.
    pub fn stop_detached(&mut self) -> Option<JoinHandle<()>> {
        self.stop.signal();
        self.thread.take()
    }

    fn shutdown(&mut self) {
        self.stop.signal();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("MiSTer system worker panicked");
        }
    }
}

impl<T: Send + 'static> Drop for Worker<T> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    fn take_soon<T: Send>(w: &Worker<T>) -> T {
        // generous for qemu-arm under load
        for _ in 0..2500 {
            if let Some(v) = w.take() {
                return v;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("no result posted");
    }

    #[test]
    fn sleeps_until_a_source_is_ready_then_posts() {
        let (mut tx, rx) = UnixStream::pair().unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = {
            let wakes = Arc::clone(&wakes);
            let waker: Waker = Arc::new(move || {
                wakes.fetch_add(1, Ordering::SeqCst);
            });
            Worker::spawn("test", Some(waker), move |ctx: &WorkerContext<Vec<u8>>| {
                let mut rx = rx;
                loop {
                    match ctx.wait(&[Source::readable(rx.as_fd())]).unwrap() {
                        Ready::Stop => return,
                        Ready::Sources(m) => {
                            assert_eq!(m, 1);
                            let mut buf = [0u8; 16];
                            let n = std::io::Read::read(&mut rx, &mut buf).unwrap();
                            ctx.post(buf[..n].to_vec());
                        }
                        Ready::Timeout => unreachable!("no timeout"),
                    }
                }
            })
            .unwrap()
        };
        assert!(w.take().is_none());
        tx.write_all(b"up").unwrap();
        assert_eq!(take_soon(&w), b"up");
        // the waker runs right after the post
        for _ in 0..2500 {
            if wakes.load(Ordering::SeqCst) != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert!(!w.is_finished());
        w.stop();
    }

    #[test]
    fn drop_stops_a_sleeping_body() {
        let (_tx, rx) = UnixStream::pair().unwrap();
        let returned = Arc::new(AtomicBool::new(false));
        let w = {
            let returned = Arc::clone(&returned);
            Worker::spawn("test", None, move |ctx: &WorkerContext<()>| {
                assert_eq!(
                    ctx.wait(&[Source::readable(rx.as_fd())]).unwrap(),
                    Ready::Stop
                );
                assert!(ctx.stopped());
                returned.store(true, Ordering::SeqCst);
            })
            .unwrap()
        };
        drop(w);
        assert!(returned.load(Ordering::SeqCst));
    }

    #[test]
    fn a_detached_stop_does_not_wait_for_the_body() {
        let (_tx, rx) = UnixStream::pair().unwrap();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let returned = Arc::new(AtomicBool::new(false));
        let mut w = {
            let returned = Arc::clone(&returned);
            Worker::spawn("test", None, move |ctx: &WorkerContext<()>| {
                assert_eq!(
                    ctx.wait(&[Source::readable(rx.as_fd())]).unwrap(),
                    Ready::Stop
                );
                // a slow cleanup (a daemon that does not answer)
                release_rx.recv().unwrap();
                returned.store(true, Ordering::SeqCst);
            })
            .unwrap()
        };
        let thread = w.stop_detached().expect("the thread");
        // dropping the worker waits for nothing
        drop(w);
        assert!(!returned.load(Ordering::SeqCst));
        release_tx.send(()).unwrap();
        thread.join().unwrap();
        assert!(returned.load(Ordering::SeqCst));
    }

    #[test]
    fn latest_post_wins_and_timeouts_are_reported() {
        let w = Worker::spawn("test", None, |ctx: &WorkerContext<u32>| {
            ctx.post(1);
            ctx.post(2);
            assert_eq!(ctx.wait_timeout(&[], 1).unwrap(), Ready::Timeout);
            ctx.post(3);
        })
        .unwrap();
        while !w.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(w.take(), Some(3));
        assert_eq!(w.take(), None);
    }

    #[test]
    fn too_many_sources_is_an_error() {
        let pairs: Vec<_> = (0..=MAX_SOURCES)
            .map(|_| UnixStream::pair().unwrap())
            .collect();
        let w = Worker::spawn("test", None, move |ctx: &WorkerContext<bool>| {
            let sources: Vec<_> = pairs
                .iter()
                .map(|(_, rx)| Source::readable(rx.as_fd()))
                .collect();
            ctx.post(ctx.wait(&sources).is_err());
        })
        .unwrap();
        assert!(take_soon(&w));
    }

    #[test]
    fn ready_mask() {
        assert!(Ready::Sources(0b101).is_ready(0));
        assert!(!Ready::Sources(0b101).is_ready(1));
        assert!(Ready::Sources(0b101).is_ready(2));
        assert!(!Ready::Stop.is_ready(0));
        assert!(!Ready::Sources(0xFF).is_ready(9));
    }
}
