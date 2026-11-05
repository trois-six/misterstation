//! Power-off and reboot on MiSTer Linux.
//!
//! ES runs `sudo shutdown`, which MiSTer Linux (Buildroot, BusyBox init)
//! does not have. BusyBox init reboots on `SIGTERM` and powers off on
//! `SIGUSR2`, after running its shutdown actions and syncing the disks;
//! the DE10-Nano cannot cut its own power, so power-off halts it.

/// The signal BusyBox init (pid 1) handles for each request.
fn init_signal(reboot: bool) -> libc::c_int {
    if reboot { libc::SIGTERM } else { libc::SIGUSR2 }
}

fn signal_init(reboot: bool) -> i32 {
    // a Wi-Fi menu closed just before saves the daemon's configuration on
    // its own thread: let it finish
    #[cfg(any(feature = "mister-system", test))]
    crate::app::mister::system::wpa::wait_closed();
    // SAFETY: plain system calls without pointers.
    unsafe {
        libc::sync();
        if libc::kill(1, init_signal(reboot)) == 0 {
            return 0;
        }
    }
    log::error!(
        "MiSTer: could not signal init: {}",
        std::io::Error::last_os_error()
    );
    -1
}

/// Reboots the board.
pub fn reboot() -> i32 {
    signal_init(true)
}

/// Powers off (halts) the board.
pub fn shutdown() -> i32 {
    signal_init(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busybox_init_signals() {
        assert_eq!(init_signal(true), libc::SIGTERM);
        assert_eq!(init_signal(false), libc::SIGUSR2);
    }
}
