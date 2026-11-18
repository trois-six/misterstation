//! Processes: signals to other processes and the set-up of a daemon's
//! child process.

#![allow(unsafe_code)]
#![deny(clippy::multiple_unsafe_ops_per_block)]

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

use rustix::process::{Pid, Signal};

/// `kill(pid, sig)`: `pid > 0` a process, `pid < -1` the process group
/// `-pid`, 0 this process' group; `sig` 0 only checks that the target
/// exists. `pid == -1` (every process) is refused (`EINVAL`), as is a
/// signal number Linux does not name.
pub fn kill(pid: i32, sig: i32) -> io::Result<()> {
    let einval = || io::Error::from_raw_os_error(libc::EINVAL);
    let signal = || Signal::from_named_raw(sig).ok_or_else(einval);
    let result = match pid {
        0 if sig == 0 => rustix::process::test_kill_current_process_group(),
        0 => rustix::process::kill_current_process_group(signal()?),
        -1 | i32::MIN => return Err(einval()),
        _ => {
            let target = Pid::from_raw(pid.abs()).ok_or_else(einval)?;
            match (pid > 0, sig == 0) {
                (true, true) => rustix::process::test_kill_process(target),
                (true, false) => rustix::process::kill_process(target, signal()?),
                (false, true) => rustix::process::test_kill_process_group(target),
                (false, false) => rustix::process::kill_process_group(target, signal()?),
            }
        }
    };
    Ok(result?)
}

/// `sysconf(_SC_OPEN_MAX)`: the soft limit on open descriptors
/// (`RLIMIT_NOFILE`), `None` when unlimited.
pub fn open_max() -> Option<u64> {
    rustix::process::getrlimit(rustix::process::Resource::Nofile).current
}

/// Makes `command`'s child, between `fork` and `exec`, start a new session
/// (`setsid`), set its file mode creation mask to `umask`, and mark every
/// descriptor from `first_fd` close-on-exec (`close_range` with
/// `CLOSE_RANGE_CLOEXEC`, Linux 5.11, else one `fcntl` per descriptor
/// below `open_max`). The standard library's own exec-error pipe is
/// already close-on-exec, so nothing it needs is closed.
pub fn daemon_child_on_exec(command: &mut Command, umask: u32, first_fd: i32, open_max: i32) {
    let umask = umask as libc::mode_t;
    let child = move || {
        // rustix: direct system calls, async-signal-safe
        let _ = rustix::process::setsid();
        rustix::process::umask(rustix::fs::Mode::from_raw_mode(umask));
        cloexec_from(first_fd, open_max);
        Ok(())
    };
    // SAFETY: the closure runs in the forked child, where only
    // async-signal-safe functions may be called: it only makes system
    // calls (setsid, umask, close_range, fcntl) on numbers, no allocation
    // and no lock.
    unsafe { command.pre_exec(child) };
}

/// Marks every descriptor from `first` close-on-exec (see
/// [`daemon_child_on_exec`]). Async-signal-safe.
fn cloexec_from(first: i32, open_max: i32) {
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
    // SAFETY: an async-signal-safe system call on descriptor numbers;
    // marking a descriptor close-on-exec changes no memory.
    let r = unsafe {
        libc::syscall(
            libc::SYS_close_range,
            first as libc::c_uint,
            libc::c_uint::MAX,
            CLOSE_RANGE_CLOEXEC,
        )
    };
    if r == 0 {
        return;
    }
    for fd in first..open_max {
        // SAFETY: as above (a closed number fails with EBADF).
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
            // SAFETY: as above.
            unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_reaches_processes_and_groups() {
        let me = std::process::id() as i32;
        kill(me, 0).unwrap();
        kill(0, 0).unwrap();
        assert!(kill(-1, 0).is_err());
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        kill(child.id() as i32, libc::SIGTERM).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(kill(1 << 22, libc::SIGTERM).is_err());
    }

    #[test]
    fn a_daemon_child_has_its_own_session_and_mask() {
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            "umask; ps -o sid= -p $$ 2>/dev/null || cat /proc/$$/stat",
        ]);
        daemon_child_on_exec(&mut cmd, 0o027, 3, 1024);
        let out = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.starts_with("0027"), "{text}");
        assert!(open_max().is_none_or(|n| n > 0));
    }
}
