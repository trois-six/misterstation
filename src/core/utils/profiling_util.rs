//! Port of `es-core/src/utils/ProfilingUtil.{h,cpp}` (`Utils::Profiling`).
//!
//! In ES the whole file and the `ProfileBegin` / `ProfileEnd` /
//! `ProfileScope` / `ProfileDump` macros only exist with `USE_PROFILING`.
//! Here the functions are always compiled (and tested) and the macros
//! ([`profile_begin!`](crate::profile_begin), [`profile_end!`](crate::profile_end),
//! [`profile_scope!`](crate::profile_scope), [`profile_dump!`](crate::profile_dump))
//! expand to nothing unless the `profiling` cargo feature is enabled.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{SystemTime, UNIX_EPOCH};

/// `Profile`.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub message: String,
    pub time_begin: f64,
    pub time_total: f64,
    pub time_external: f64,
    pub time_min: f64,
    pub time_max: f64,
    pub call_count: u32,
}

/// `ThreadStack`: indices into the profile list.
struct ThreadStack {
    stack: Vec<usize>,
    id: ThreadId,
}

struct State {
    profiles: Vec<Profile>,
    thread_stacks: Vec<ThreadStack>,
    counter: u32,
}

static STATE: Mutex<State> = Mutex::new(State {
    profiles: Vec::new(),
    thread_stacks: Vec::new(),
    counter: 0,
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `getFrequency`.
fn get_frequency() -> f64 {
    1.0 / 1000000.0
}

/// `getCounter`: `gettimeofday` in microseconds.
fn get_counter() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    now.as_secs() * 1000000 + u64::from(now.subsec_micros())
}

/// `getTime`, in seconds.
fn get_time() -> f64 {
    get_counter() as f64 * get_frequency()
}

/// `_generateIndex`.
pub fn generate_index() -> u32 {
    let mut state = lock();
    let index = state.counter;
    state.counter += 1;
    index
}

/// `_begin`.
pub fn begin(index: u32, message: &str) {
    let thread_id = std::thread::current().id();
    let mut state = lock();
    let state = &mut *state;

    let stack_index = match state.thread_stacks.iter().rposition(|t| t.id == thread_id) {
        Some(i) => i,
        None => {
            state.thread_stacks.push(ThreadStack {
                stack: Vec::new(),
                id: thread_id,
            });
            state.thread_stacks.len() - 1
        }
    };

    while state.profiles.len() < state.counter as usize {
        state.profiles.push(Profile {
            message: String::new(),
            time_begin: 0.0,
            time_total: 0.0,
            time_external: 0.0,
            time_min: 999999999.0,
            time_max: 0.0,
            call_count: 0,
        });
    }

    let index = index as usize;
    state.thread_stacks[stack_index].stack.push(index);

    let profile = &mut state.profiles[index];
    profile.message = message.to_owned();
    profile.time_begin = get_time();
}

/// `_end`: returns the elapsed time truncated to an `int` (whole seconds,
/// as ES's `return timeElapsed;` does). ES bug fixed: ES dereferences a
/// null stack when `_end` has no matching `_begin`; this returns 0
/// instead.
pub fn end() -> i32 {
    let time_end = get_time();
    let thread_id = std::thread::current().id();
    let mut state = lock();
    let state = &mut *state;

    let Some(thread_stack) = state
        .thread_stacks
        .iter_mut()
        .rev()
        .find(|t| t.id == thread_id)
    else {
        return 0;
    };
    let Some(index) = thread_stack.stack.pop() else {
        return 0;
    };
    let profile = &mut state.profiles[index];

    // timer wrapped (~24 days)
    if time_end < profile.time_begin {
        return 0;
    }

    let time_elapsed = time_end - profile.time_begin;

    profile.time_total += time_elapsed;
    profile.time_min = if profile.time_min < time_elapsed {
        profile.time_min
    } else {
        time_elapsed
    };
    profile.time_max = if profile.time_max > time_elapsed {
        profile.time_max
    } else {
        time_elapsed
    };
    profile.call_count += 1;

    if let Some(&top) = thread_stack.stack.last() {
        state.profiles[top].time_external += time_elapsed;
    }

    time_elapsed as i32
}

/// `%W.Pf` as glibc prints it (including `nan` / `-nan` / `inf`).
fn fmt_f(value: f64, width: usize, precision: usize) -> String {
    let s = if value.is_nan() {
        if value.is_sign_negative() {
            "-nan".to_owned()
        } else {
            "nan".to_owned()
        }
    } else if value.is_infinite() {
        if value < 0.0 {
            "-inf".to_owned()
        } else {
            "inf".to_owned()
        }
    } else {
        format!("{value:.precision$}")
    };
    format!("{s:>width$}")
}

/// `%-Ns`: left-aligned, padded to `width` bytes like printf.
fn fmt_left(s: &str, width: usize) -> String {
    let mut out = s.to_owned();
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(s.len())));
    out
}

/// `snprintf(buffer, 1024, ...)`: at most 1023 bytes.
fn truncate_1024(mut s: String) -> String {
    if s.len() > 1023 {
        let mut end = 1023;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

/// The lines `_dump` logs (header first), then clears the profiles.
pub fn dump_lines() -> Vec<String> {
    let mut lines = Vec::new();
    let mut state = lock();

    state.profiles.sort_by(|a, b| a.message.cmp(&b.message));

    if !state.profiles.is_empty() {
        let longest_message = state
            .profiles
            .iter()
            .map(|p| p.message.len())
            .max()
            .unwrap_or(0);

        lines.push(truncate_1024(format!(
            "{}\t{:>12}\t{:>12}\t{:>12}\t{:>12}\t{:>12}\t{:>20}\t{:>20}",
            fmt_left("Message", longest_message),
            "Calls",
            "Total Time",
            "Avg Time",
            "Min Time",
            "Max Time",
            "Internal Total Time",
            "Internal Avg Time"
        )));

        for profile in &state.profiles {
            if !profile.message.is_empty() {
                let calls = f64::from(profile.call_count);
                let internal = profile.time_total - profile.time_external;
                lines.push(truncate_1024(format!(
                    "{}\t{:>12}\t{}\t{}\t{}\t{}\t{}\t{}",
                    fmt_left(&profile.message, longest_message),
                    profile.call_count,
                    fmt_f(profile.time_total, 12, 6),
                    fmt_f(profile.time_total / calls, 12, 6),
                    fmt_f(profile.time_min, 12, 6),
                    fmt_f(profile.time_max, 12, 6),
                    fmt_f(internal, 20, 6),
                    fmt_f(internal / calls, 20, 6)
                )));
            }
        }

        state.profiles.clear();
    }

    state.thread_stacks.clear();

    lines
}

/// `_dump`: logs the profile table at debug level and clears it.
pub fn dump() {
    for line in dump_lines() {
        log::debug!("{line}");
    }
}

/// `Utils::Profiling::Scope`: `_begin` on creation, `_end` on drop.
pub struct Scope(());

impl Scope {
    pub fn new(index: u32, message: &str) -> Self {
        begin(index, message);
        Self(())
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        end();
    }
}

/// `ProfileBegin(message)`.
#[macro_export]
macro_rules! profile_begin {
    ($message:expr) => {
        #[cfg(feature = "profiling")]
        {
            static INDEX: ::std::sync::OnceLock<u32> = ::std::sync::OnceLock::new();
            $crate::core::utils::profiling_util::begin(
                *INDEX.get_or_init($crate::core::utils::profiling_util::generate_index),
                &$message,
            );
        }
    };
}

/// `ProfileEnd()`.
#[macro_export]
macro_rules! profile_end {
    () => {
        #[cfg(feature = "profiling")]
        {
            $crate::core::utils::profiling_util::end();
        }
    };
}

/// `ProfileScope(message)`: profiles until the end of the enclosing block.
#[macro_export]
macro_rules! profile_scope {
    ($message:expr) => {
        #[cfg(feature = "profiling")]
        static __PROFILE_INDEX: ::std::sync::OnceLock<u32> = ::std::sync::OnceLock::new();
        #[cfg(feature = "profiling")]
        let __profile_scope = $crate::core::utils::profiling_util::Scope::new(
            *__PROFILE_INDEX.get_or_init($crate::core::utils::profiling_util::generate_index),
            &$message,
        );
    };
}

/// `ProfileDump()`.
#[macro_export]
macro_rules! profile_dump {
    () => {
        #[cfg(feature = "profiling")]
        {
            $crate::core::utils::profiling_util::dump();
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The profile table is global: one test at a time.
    static TABLE: Mutex<()> = Mutex::new(());

    #[test]
    fn begin_end_dump() {
        let _table = TABLE.lock().unwrap_or_else(PoisonError::into_inner);
        let outer = generate_index();
        let inner = generate_index();
        for _ in 0..2 {
            let _scope = Scope::new(outer, "outer");
            begin(inner, "inner");
            assert_eq!(end(), 0);
        }
        // the other tests of the crate do not profile, so only these two
        let lines = dump_lines();
        let header = &lines[0];
        assert!(header.starts_with("Message\t       Calls\t  Total Time\t    Avg Time"));
        assert!(header.ends_with("\t Internal Total Time\t   Internal Avg Time"));
        let inner_line = lines.iter().find(|l| l.starts_with("inner")).unwrap();
        let outer_line = lines.iter().find(|l| l.starts_with("outer")).unwrap();
        assert!(inner_line.starts_with("inner\t           2\t"));
        assert!(outer_line.starts_with("outer\t           2\t"));
        assert!(dump_lines().is_empty());
    }

    #[test]
    fn macros_expand() {
        let _table = TABLE.lock().unwrap_or_else(PoisonError::into_inner);
        {
            crate::profile_scope!(String::from("macro scope"));
            crate::profile_begin!("macro begin");
            crate::profile_end!();
        }
        crate::profile_dump!();
    }

    #[test]
    fn printf_like_formatting() {
        assert_eq!(fmt_f(1.5, 12, 6), "    1.500000");
        assert_eq!(fmt_f(f64::NAN, 12, 6).trim(), "nan");
        assert_eq!(fmt_f(-f64::NAN, 6, 6), "  -nan");
        assert_eq!(fmt_f(f64::INFINITY, 5, 6), "  inf");
        assert_eq!(fmt_left("é", 3), "é ");
        assert_eq!(truncate_1024("x".repeat(2000)).len(), 1023);
    }
}
