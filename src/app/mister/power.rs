//! Power-off and reboot on MiSTer Linux.
//!
//! ES runs `sudo shutdown`, which MiSTer Linux (Buildroot, BusyBox init)
//! does not have. BusyBox init reboots on `SIGTERM` and powers off on
//! `SIGUSR2`, after running its shutdown actions and syncing the disks;
//! the DE10-Nano cannot cut its own power, so power-off halts it.

/// The signal BusyBox init (pid 1) handles for each request.
fn init_signal(reboot: bool) -> rustix::process::Signal {
    use rustix::process::Signal;
    if reboot { Signal::TERM } else { Signal::USR2 }
}

fn signal_init(reboot: bool) -> i32 {
    // a Wi-Fi menu closed just before saves the daemon's configuration on
    // its own thread: let it finish
    #[cfg(any(feature = "mister-system", test))]
    crate::app::mister::system::wpa::wait_closed();
    rustix::fs::sync();
    match rustix::process::kill_process(rustix::process::Pid::INIT, init_signal(reboot)) {
        Ok(()) => 0,
        Err(e) => {
            log::error!("MiSTer: could not signal init: {}", std::io::Error::from(e));
            -1
        }
    }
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
        assert_eq!(init_signal(true).as_raw(), libc::SIGTERM);
        assert_eq!(init_signal(false).as_raw(), libc::SIGUSR2);
    }
}
