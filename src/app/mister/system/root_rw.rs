//! Temporary read-write remount of the root file system.
//!
//! MiSTer Linux's root is `linux/linux.img`, an ext4 image on the SD card,
//! loop-mounted read-only (`ro` on the kernel command line). Every change
//! under `/etc` (hostname, `dhcpcd.conf`, `/etc/shadow`, init script
//! renames) needs it read-write for the time of the write. `/etc/profile`
//! remounts it read-write for every login shell, so it may already be
//! read-write: the state is checked with `statvfs` (`ST_RDONLY`) and only
//! what was changed is restored.
//!
//! [`RootRwManager::acquire`] returns a [`RootRw`] guard. Guards are
//! reference-counted per mount point: the first one remounts read-write,
//! the last one released syncs and remounts read-only again, so two menus
//! writing at the same time never pull the root from under each other. A
//! read-only remount refused with `EBUSY` (a file opened for writing
//! elsewhere) leaves the root read-write and is reported, not retried.
//!
//! Mount flags other than `MS_RDONLY` (`noatime`, `nodiratime`, `nosuid`...)
//! are carried over from the `statvfs` flags, since `MS_REMOUNT` resets the
//! per-mount flags it is not given.
//!
//! Not used yet: the root file system writers come with wave 5 of the
//! system integration.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

/// `statvfs` `f_flag` bits (`<sys/statvfs.h>`, kernel `ST_*`), spelled out
/// since the libc crate does not define all of them on every target.
mod st {
    pub const RDONLY: u64 = 0x0001;
    pub const NOSUID: u64 = 0x0002;
    pub const NODEV: u64 = 0x0004;
    pub const NOEXEC: u64 = 0x0008;
    pub const SYNCHRONOUS: u64 = 0x0010;
    pub const MANDLOCK: u64 = 0x0040;
    pub const NOATIME: u64 = 0x0400;
    pub const NODIRATIME: u64 = 0x0800;
    pub const RELATIME: u64 = 0x1000;
}

/// `mount(2)` flags (`<linux/mount.h>`).
mod ms {
    pub const RDONLY: u64 = 1;
    pub const NOSUID: u64 = 2;
    pub const NODEV: u64 = 4;
    pub const NOEXEC: u64 = 8;
    pub const SYNCHRONOUS: u64 = 16;
    pub const REMOUNT: u64 = 32;
    pub const MANDLOCK: u64 = 64;
    pub const NOATIME: u64 = 1024;
    pub const NODIRATIME: u64 = 2048;
    pub const RELATIME: u64 = 1 << 21;
}

/// Whether `statvfs` flags say read-only.
pub fn is_read_only(st_flags: u64) -> bool {
    st_flags & st::RDONLY != 0
}

/// The `mount(2)` flags remounting a file system whose `statvfs` flags are
/// `st_flags`, read-only or read-write, keeping its other flags.
pub fn remount_flags(st_flags: u64, read_only: bool) -> u64 {
    const MAP: [(u64, u64); 8] = [
        (st::NOSUID, ms::NOSUID),
        (st::NODEV, ms::NODEV),
        (st::NOEXEC, ms::NOEXEC),
        (st::SYNCHRONOUS, ms::SYNCHRONOUS),
        (st::MANDLOCK, ms::MANDLOCK),
        (st::NOATIME, ms::NOATIME),
        (st::NODIRATIME, ms::NODIRATIME),
        (st::RELATIME, ms::RELATIME),
    ];
    let mut flags = ms::REMOUNT;
    for (st_bit, ms_bit) in MAP {
        if st_flags & st_bit != 0 {
            flags |= ms_bit;
        }
    }
    if read_only {
        flags |= ms::RDONLY;
    }
    flags
}

/// The system calls behind [`RootRw`], replaceable in tests.
pub trait MountOps: Send + Sync {
    /// `statvfs(2)` `f_flag`.
    fn mount_flags(&self, path: &Path) -> io::Result<u64>;
    /// `mount(NULL, path, NULL, flags, NULL)`.
    fn remount(&self, path: &Path, flags: u64) -> io::Result<()>;
    /// `sync(2)`.
    fn sync(&self);
}

/// The real system calls.
pub struct SysMountOps;

impl MountOps for SysMountOps {
    fn mount_flags(&self, path: &Path) -> io::Result<u64> {
        Ok(rustix::fs::statvfs(path)?.f_flag.bits())
    }

    fn remount(&self, path: &Path, flags: u64) -> io::Result<()> {
        // the kernel ignores the source and the type of a remount (empty
        // here); no data, as Main's NULL
        rustix::mount::mount(
            "",
            path,
            "",
            rustix::mount::MountFlags::from_bits_retain(flags as _),
            None::<&std::ffi::CStr>,
        )?;
        Ok(())
    }

    fn sync(&self) {
        rustix::fs::sync();
    }
}

#[derive(Default)]
struct State {
    /// Guards alive.
    users: usize,
    /// The `statvfs` flags seen by the first guard when it remounted the
    /// file system read-write; `None` when it was already read-write.
    restore: Option<u64>,
}

/// Read-write access to one mount point, shared by the guards it hands
/// out. See the module documentation.
pub struct RootRwManager<O: MountOps> {
    mount_point: PathBuf,
    ops: O,
    state: Mutex<State>,
}

/// Manager of the real root file system.
static ROOT: LazyLock<RootRwManager<SysMountOps>> =
    LazyLock::new(|| RootRwManager::new("/", SysMountOps));

/// Makes `/` writable until the returned guard is released.
pub fn acquire_root() -> io::Result<RootRw<'static, SysMountOps>> {
    ROOT.acquire()
}

impl<O: MountOps> RootRwManager<O> {
    pub fn new(mount_point: impl Into<PathBuf>, ops: O) -> Self {
        Self {
            mount_point: mount_point.into(),
            ops,
            state: Mutex::new(State::default()),
        }
    }

    /// Makes the mount point writable (remounting it read-write if it is
    /// read-only and no other guard did) until the guard is released.
    pub fn acquire(&self) -> io::Result<RootRw<'_, O>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.users == 0 {
            let flags = self.ops.mount_flags(&self.mount_point)?;
            if is_read_only(flags) {
                self.ops
                    .remount(&self.mount_point, remount_flags(flags, false))
                    .map_err(|e| {
                        log::error!(
                            "MiSTer: cannot remount {} read-write: {e}",
                            self.mount_point.display()
                        );
                        e
                    })?;
                log::info!(
                    "MiSTer: {} remounted read-write",
                    self.mount_point.display()
                );
                state.restore = Some(flags);
            } else {
                state.restore = None;
            }
        }
        state.users += 1;
        Ok(RootRw {
            manager: self,
            released: false,
        })
    }

    /// Number of guards alive.
    #[cfg(test)]
    pub fn users(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .users
    }

    fn release(&self) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.users = state.users.saturating_sub(1);
        if state.users > 0 {
            return Ok(());
        }
        let Some(flags) = state.restore.take() else {
            return Ok(());
        };
        self.ops.sync();
        match self
            .ops
            .remount(&self.mount_point, remount_flags(flags, true))
        {
            Ok(()) => {
                log::info!("MiSTer: {} remounted read-only", self.mount_point.display());
                Ok(())
            }
            Err(e) => {
                log::warn!(
                    "MiSTer: {} left read-write, read-only remount failed: {e}",
                    self.mount_point.display()
                );
                Err(e)
            }
        }
    }
}

/// Write access to a mount point; see [`RootRwManager::acquire`]. Dropping
/// it releases it (logging a failure); [`RootRw::release`] reports it.
pub struct RootRw<'a, O: MountOps> {
    manager: &'a RootRwManager<O>,
    released: bool,
}

impl<O: MountOps> RootRw<'_, O> {
    /// Releases the guard. When it was the last one and the mount point was
    /// read-only before, syncs and remounts it read-only; an error (most
    /// likely `EBUSY`) means it stays read-write.
    pub fn release(mut self) -> io::Result<()> {
        self.released = true;
        self.manager.release()
    }
}

impl<O: MountOps> Drop for RootRw<'_, O> {
    fn drop(&mut self) {
        if !self.released {
            let _ = self.manager.release();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake mount: its flags and the calls made.
    struct Fake {
        flags: Mutex<u64>,
        calls: Mutex<Vec<String>>,
        busy: bool,
    }

    impl Fake {
        fn new(flags: u64) -> Self {
            Self {
                flags: Mutex::new(flags),
                calls: Mutex::new(Vec::new()),
                busy: false,
            }
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl MountOps for Fake {
        fn mount_flags(&self, _: &Path) -> io::Result<u64> {
            Ok(*self.flags.lock().unwrap())
        }
        fn remount(&self, path: &Path, flags: u64) -> io::Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("remount {} {flags:#x}", path.display()));
            if self.busy && flags & ms::RDONLY != 0 {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
            let mut f = self.flags.lock().unwrap();
            *f = if flags & ms::RDONLY != 0 {
                *f | st::RDONLY
            } else {
                *f & !st::RDONLY
            };
            Ok(())
        }
        fn sync(&self) {
            self.calls.lock().unwrap().push("sync".into());
        }
    }

    // `/` of MiSTer Linux: ext4 `ro,noatime,nodiratime` (fstab)
    const MISTER_ROOT: u64 = st::RDONLY | st::NOATIME | st::NODIRATIME;

    #[test]
    #[allow(clippy::unnecessary_cast)] // c_ulong is u32 on ARM
    fn remount_flags_keep_the_other_mount_flags() {
        assert_eq!(
            remount_flags(MISTER_ROOT, false),
            ms::REMOUNT | ms::NOATIME | ms::NODIRATIME
        );
        assert_eq!(
            remount_flags(MISTER_ROOT, true),
            ms::REMOUNT | ms::RDONLY | ms::NOATIME | ms::NODIRATIME
        );
        assert_eq!(
            remount_flags(st::NOSUID | st::NODEV | st::NOEXEC | st::RELATIME, false),
            ms::REMOUNT | ms::NOSUID | ms::NODEV | ms::NOEXEC | ms::RELATIME
        );
        assert_eq!(ms::REMOUNT, libc::MS_REMOUNT as u64);
        assert_eq!(ms::RELATIME, libc::MS_RELATIME as u64);
        assert_eq!(ms::NODIRATIME, libc::MS_NODIRATIME as u64);
    }

    #[test]
    fn read_only_root_is_remounted_and_restored_once() {
        let m = RootRwManager::new("/", Fake::new(MISTER_ROOT));
        let a = m.acquire().unwrap();
        let b = m.acquire().unwrap();
        assert_eq!(m.users(), 2);
        drop(a);
        assert_eq!(m.ops.calls(), ["remount / 0xc20"]);
        b.release().unwrap();
        assert_eq!(m.users(), 0);
        assert_eq!(
            m.ops.calls(),
            ["remount / 0xc20", "sync", "remount / 0xc21"]
        );
        assert!(is_read_only(*m.ops.flags.lock().unwrap()));
    }

    #[test]
    fn writable_root_is_left_alone() {
        // after an SSH login, /etc/profile has remounted it read-write
        let m = RootRwManager::new("/", Fake::new(st::NOATIME));
        m.acquire().unwrap().release().unwrap();
        assert!(m.ops.calls().is_empty());
        assert!(!is_read_only(*m.ops.flags.lock().unwrap()));
    }

    #[test]
    fn busy_root_stays_writable_and_is_reported() {
        let mut fake = Fake::new(MISTER_ROOT);
        fake.busy = true;
        let m = RootRwManager::new("/", fake);
        let err = m.acquire().unwrap().release().unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::EBUSY));
        assert!(!is_read_only(*m.ops.flags.lock().unwrap()));
        // the next guard finds it read-write and leaves it so
        m.acquire().unwrap().release().unwrap();
        assert_eq!(m.ops.calls().len(), 3);
    }

    #[test]
    fn real_statvfs_reads_flags() {
        let flags = SysMountOps.mount_flags(Path::new("/proc")).unwrap();
        // the flags /proc is mounted with here (nosuid,nodev,noexec on
        // most systems, but rw,relatime on Raspberry Pi OS): its line of
        // /proc/self/mountinfo, "<id> <parent> <dev> <root> /proc <options> ..."
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
        let options = mountinfo
            .lines()
            .map(|l| l.split(' ').collect::<Vec<_>>())
            .rfind(|f| f.len() > 5 && f[4] == "/proc")
            .map(|f| f[5].to_owned())
            .expect("/proc in /proc/self/mountinfo");
        let expected = [
            ("ro", st::RDONLY),
            ("nosuid", st::NOSUID),
            ("nodev", st::NODEV),
            ("noexec", st::NOEXEC),
        ]
        .iter()
        .filter(|(name, _)| options.split(',').any(|o| o == *name))
        .fold(0, |acc, (_, flag)| acc | flag);
        let checked = st::RDONLY | st::NOSUID | st::NODEV | st::NOEXEC;
        assert_eq!(flags & checked, expected, "/proc mounted {options}");
        assert!(
            SysMountOps
                .mount_flags(Path::new("/nonexistent/x"))
                .is_err()
        );
    }
}
