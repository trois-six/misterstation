//! The kernel clock's synchronization state (`adjtimex`, which `rustix`
//! does not offer).

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::io;

/// What a read-only `adjtimex` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Adjtimex {
    /// The clock state (`TIME_OK`...`TIME_ERROR`).
    pub state: i32,
    /// `timex.status` (`STA_*` flags).
    pub status: i32,
    /// `timex.maxerror` and `timex.esterror`, microseconds.
    pub max_error_us: i64,
    pub est_error_us: i64,
}

/// `adjtimex` with `modes` 0: reads the state, changes nothing (no
/// privilege needed).
pub fn adjtimex_read() -> io::Result<Adjtimex> {
    // SAFETY: an all-zero timex is valid; with modes 0 the kernel only
    // fills it in.
    let mut tx: libc::timex = unsafe { std::mem::zeroed() };
    // SAFETY: `tx` is a valid, writable timex.
    let state = unsafe { libc::adjtimex(&raw mut tx) };
    if state < 0 {
        return Err(io::Error::last_os_error());
    }
    #[allow(clippy::unnecessary_cast)]
    Ok(Adjtimex {
        state,
        status: tx.status as i32,
        max_error_us: tx.maxerror as i64,
        est_error_us: tx.esterror as i64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_clock_state() {
        let t = adjtimex_read().unwrap();
        assert!((0..=5).contains(&t.state), "{t:?}");
    }
}
