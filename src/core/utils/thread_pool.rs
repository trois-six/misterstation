//! Port of `es-core/src/utils/ThreadPool.{h,cpp}` (`Utils::ThreadPool`).
//!
//! Same semantics as ES: `hardware_concurrency() - 1` workers take items
//! from a FIFO queue (Batocera's pool size, two workers per core, with
//! [`ThreadPool::with_threads_by_core`]); once [`ThreadPool::wait`] has been called, a worker
//! that finds the queue empty exits ("Extra code : Exit finished threads");
//! dropping the pool stops the workers (pending items are discarded) and
//! joins them.
//!
//! Deliberate difference: ES's idle workers poll the queue every
//! millisecond and `wait()` spins on `std::this_thread::yield()`; here they
//! block on condition variables, which gives the same ordering and results
//! without burning one of the DE10-Nano's two cores. `wait_with` still
//! calls its callback every `delay` ms while work is pending, but returns as
//! soon as the last item finishes instead of finishing the current sleep.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

/// `work_function`.
pub type WorkFunction = Box<dyn FnOnce() + Send + 'static>;

struct State {
    running: bool,
    waiting: bool,
    work_queue: VecDeque<WorkFunction>,
    num_work: usize,
}

struct Shared {
    state: Mutex<State>,
    /// Signalled when work is queued or the pool state changes.
    wake_workers: Condvar,
    /// Signalled when `num_work` drops to 0.
    work_done: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `Utils::ThreadPool`.
pub struct ThreadPool {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

/// `std::thread::hardware_concurrency()` (libstdc++ uses the number of
/// online processors), 0 when unknown.
fn hardware_concurrency() -> usize {
    crate::core::sys::online_cpus()
}

fn do_work(shared: &Shared) {
    let mut state = shared.lock();

    while state.running {
        if let Some(work) = state.work_queue.pop_front() {
            drop(state);

            // ES: try { work(); } catch (...) {}
            let _ = catch_unwind(AssertUnwindSafe(work));

            state = shared.lock();
            state.num_work -= 1;
            if state.num_work == 0 {
                shared.work_done.notify_all();
            }
        } else {
            // Extra code : Exit finished threads
            if state.waiting {
                return;
            }

            state = shared
                .wake_workers
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl ThreadPool {
    /// `ThreadPool()`: starts `hardware_concurrency() - 1` workers.
    ///
    /// ES bug fixed: on a single-core machine ES starts no worker, and
    /// `wait()` never returns once work is queued (ES's only caller creates
    /// a pool with more than 2 cores, but nothing in the pool says so).
    /// There is always at least one worker.
    pub fn new() -> Self {
        Self::with_threads(hardware_concurrency().saturating_sub(1))
    }

    /// Batocera's `ThreadPool(poolName, threadByCore)`: `threadByCore`
    /// workers per core (Batocera's default is 2), or `-threadByCore`
    /// workers when it is negative. Batocera starts its workers at the
    /// first `wait()`; here they start at once and block until work comes,
    /// which runs the same items in the same order.
    ///
    /// Batocera bug fixed: as [`ThreadPool::new`], at least one worker
    /// (`threadByCore = 0`, or an unknown core count, started none and
    /// `wait()` never returned once work was queued).
    #[must_use]
    pub fn with_threads_by_core(thread_by_core: i32) -> Self {
        let per_core = usize::try_from(thread_by_core.unsigned_abs()).unwrap_or(usize::MAX);
        Self::with_threads(if thread_by_core < 0 {
            per_core
        } else {
            hardware_concurrency().saturating_mul(per_core)
        })
    }

    /// A pool of `num_threads` workers (at least one).
    #[must_use]
    pub fn with_threads(num_threads: usize) -> Self {
        let num_threads = num_threads.max(1);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                running: true,
                waiting: false,
                work_queue: VecDeque::new(),
                num_work: 0,
            }),
            wake_workers: Condvar::new(),
            work_done: Condvar::new(),
        });

        let threads = (0..num_threads)
            .map(|_| {
                let shared = shared.clone();
                std::thread::spawn(move || do_work(&shared))
            })
            .collect();

        Self { shared, threads }
    }

    /// `queueWorkItem`.
    pub fn queue_work_item(&self, work: WorkFunction) {
        let mut state = self.shared.lock();
        state.work_queue.push_back(work);
        state.num_work += 1;
        drop(state);
        self.shared.wake_workers.notify_one();
    }

    fn set_waiting(&self) -> MutexGuard<'_, State> {
        let mut state = self.shared.lock();
        state.waiting = true;
        // idle workers re-check the queue and exit if it is empty
        self.shared.wake_workers.notify_all();
        state
    }

    /// `wait()`: blocks until every queued item has run.
    pub fn wait(&self) {
        let mut state = self.set_waiting();
        while state.num_work > 0 {
            state = self
                .shared
                .work_done
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// `wait(work, delay = 50)`: calls `work` every `delay` ms while waiting.
    pub fn wait_with(&self, work: &mut dyn FnMut(), delay: i32) {
        let delay = Duration::from_millis(u64::try_from(delay).unwrap_or(0));
        let mut state = self.set_waiting();

        while state.num_work > 0 {
            drop(state);
            work();

            state = self.shared.lock();
            if state.num_work > 0 {
                state = self
                    .shared
                    .work_done
                    .wait_timeout_while(state, delay, |s| s.num_work > 0)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }
}

impl Default for ThreadPool {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ThreadPool {
    /// `~ThreadPool()`.
    fn drop(&mut self) {
        self.shared.lock().running = false;
        self.shared.wake_workers.notify_all();

        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[test]
    fn runs_all_items() {
        let pool = ThreadPool::new();
        let counter = Arc::new(AtomicUsize::new(0));
        for _ in 0..100 {
            let counter = counter.clone();
            pool.queue_work_item(Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }));
        }
        pool.wait();
        assert_eq!(counter.load(Ordering::SeqCst), 100);
    }

    #[test]
    fn wait_with_calls_back_and_survives_panics() {
        let pool = ThreadPool::new();
        let counter = Arc::new(AtomicUsize::new(0));
        // the items finish only once the callback ran, so that a slow
        // machine (qemu under load) cannot finish them before `wait_with`
        // starts, when ES's loop calls back nothing
        let called = Arc::new(AtomicBool::new(false));
        pool.queue_work_item(Box::new(|| panic!("ignored like ES's catch(...)")));
        for _ in 0..3 {
            let counter = counter.clone();
            let called = called.clone();
            pool.queue_work_item(Box::new(move || {
                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !called.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                counter.fetch_add(1, Ordering::SeqCst);
            }));
        }
        let mut calls = 0;
        pool.wait_with(
            &mut || {
                calls += 1;
                called.store(true, Ordering::SeqCst);
            },
            5,
        );
        assert_eq!(counter.load(Ordering::SeqCst), 3);
        assert!(calls >= 1);
    }

    #[test]
    fn batocera_pool_sizes() {
        let cores = hardware_concurrency();
        assert_eq!(
            ThreadPool::with_threads_by_core(2).threads.len(),
            (2 * cores).max(1)
        );
        assert_eq!(ThreadPool::with_threads_by_core(-3).threads.len(), 3);
        assert_eq!(ThreadPool::with_threads_by_core(0).threads.len(), 1);
        assert_eq!(ThreadPool::with_threads(0).threads.len(), 1);
        assert_eq!(
            ThreadPool::new().threads.len(),
            cores.saturating_sub(1).max(1)
        );
    }

    #[test]
    fn drop_without_wait() {
        let pool = ThreadPool::default();
        drop(pool);
    }
}
