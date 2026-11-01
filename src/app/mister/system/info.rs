//! System information for Batocera's "SYSTEM > INFORMATION" page, from the
//! sources MiSTer Linux has. Everything is read when [`collect`] is called
//! (on the menu's worker, since `statvfs` on a CIFS share goes to the
//! network), nothing is kept but the version of Main, cached by the
//! executable's size and modification time.
//!
//! | Item | Source |
//! |---|---|
//! | Main version | `$VER:yymmdd` in `/media/fat/MiSTer` (Main shows `version + 5`) |
//! | Linux version | `/MiSTer.version` (6 characters, as Main reads it) |
//! | Kernel, hostname | `/proc/sys/kernel/{osrelease,version,hostname}` |
//! | MiSTerStation | build constants |
//! | CPU | `/proc/cpuinfo`, `/proc/loadavg`, `cpu0/cpufreq` when present |
//! | Temperature | none: no HPS thermal or hwmon driver in MiSTer's kernel |
//! | Memory | `/proc/meminfo` |
//! | Storage | `statvfs` of the SD card and of the mounted USB and network drives (`/proc/self/mounts`) |
//! | Uptime | `/proc/uptime` |
//! | Display | `MiSTer_fb` `mode` |
//! | Bluetooth | adapters in `/sys/class/bluetooth` |
//! | Network | [`net::snapshot`] |
//!
//! Cost: about 15 small procfs/sysfs reads (RAM) and one `statvfs` per
//! drive; the first call also reads Main's executable once (about 1.3 MB,
//! sequentially, in 64 KiB blocks: some 30 to 60 ms on the SD card,
//! estimate).

use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::{Roots, main_root_dir, net, read_line, read_small};
use crate::app::emulation_station::{PROGRAM_BUILT_STRING, PROGRAM_VERSION_STRING};
use crate::app::mister::framebuffer::FbMode;

/// Everything the information page shows.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemInfo {
    /// Main_MiSTer's build date code (`"261010"`).
    pub main_version: Option<String>,
    /// The Linux image's version (`"260912"`).
    pub linux_version: Option<String>,
    pub kernel: KernelInfo,
    /// MiSTerStation's version and build date.
    pub misterstation_version: &'static str,
    pub misterstation_built: &'static str,
    pub cpu: CpuInfo,
    /// `/proc/loadavg`: 1, 5 and 15 minutes.
    pub load: Option<[f32; 3]>,
    /// Always `None` on a DE10-Nano (no sensor driver); shown "N/A".
    pub temperature_celsius: Option<f32>,
    pub memory: Option<MemInfo>,
    /// Main's root directory (SD card or USB storage).
    pub main_root: PathBuf,
    /// The SD card first, then USB and network drives.
    pub storages: Vec<StorageInfo>,
    pub uptime: Option<Duration>,
    /// The Linux framebuffer mode (`MiSTer_fb` driver).
    pub display: Option<FbMode>,
    /// Bluetooth adapters (`hci0`...).
    pub bluetooth_adapters: Vec<String>,
    pub network: net::NetStatus,
}

/// `/proc/sys/kernel`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KernelInfo {
    /// `osrelease` (`"6.18.38-MiSTer"`).
    pub release: Option<String>,
    /// `version` (`"#1 SMP PREEMPT ..."`).
    pub version: Option<String>,
    pub hostname: Option<String>,
}

/// `/proc/cpuinfo` and cpufreq.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuInfo {
    /// Number of `processor` entries.
    pub count: usize,
    /// `model name` of the first processor.
    pub model: Option<String>,
    /// `Hardware` (`"Altera SOCFPGA"`).
    pub hardware: Option<String>,
    /// `BogoMIPS` of the first processor.
    pub bogomips: Option<f32>,
    /// `scaling_cur_freq` and `cpuinfo_max_freq` of cpu0, in kHz, when the
    /// kernel has cpufreq.
    pub cur_freq_khz: Option<u32>,
    pub max_freq_khz: Option<u32>,
}

/// `/proc/meminfo`, in KiB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemInfo {
    pub total_kib: u64,
    pub free_kib: u64,
    /// `MemAvailable`, or `MemFree` on kernels without it.
    pub available_kib: u64,
}

/// What a drive is to Main.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    /// `/media/fat`.
    Sd,
    /// `/media/usbN`.
    Usb,
    /// CIFS/NFS under `/media/fat/cifs*` or `/media/network`.
    Network,
}

/// One drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageInfo {
    pub kind: StorageKind,
    /// The mount point, in the real layout (`/media/usb0`).
    pub mount_point: String,
    /// File system type from `/proc/self/mounts` (`exfat`, `vfat`...).
    pub fs_type: Option<String>,
    pub total_bytes: u64,
    /// `f_bsize * f_bavail`, as Main computes "Available space".
    pub available_bytes: u64,
}

/// Collects everything (see the module documentation).
pub fn collect(roots: &Roots) -> SystemInfo {
    let main_root = main_root_dir(roots);
    SystemInfo {
        main_version: main_version(&roots.media_fat.join("MiSTer")),
        linux_version: linux_version(roots),
        kernel: kernel_info(roots),
        misterstation_version: PROGRAM_VERSION_STRING,
        misterstation_built: PROGRAM_BUILT_STRING,
        cpu: cpu_info(roots),
        load: read_small(&roots.proc_dir.join("loadavg")).and_then(|s| parse_loadavg(&s)),
        temperature_celsius: None,
        memory: read_small(&roots.proc_dir.join("meminfo")).and_then(|s| parse_meminfo(&s)),
        storages: storages(roots),
        main_root,
        uptime: read_small(&roots.proc_dir.join("uptime")).and_then(|s| parse_uptime(&s)),
        display: FbMode::read(&roots.sys.join("module/MiSTer_fb/parameters/mode")),
        bluetooth_adapters: bluetooth_adapters(roots),
        network: net::snapshot(roots),
    }
}

/// The marker before Main's build date (`const char *version = "$VER:"
/// VDATE`).
const VER_MARKER: &[u8] = b"$VER:";
/// Longest version kept (VDATE is `yymmdd`).
const VER_MAX: usize = 16;

/// The version cache: executable path, size, modification time, version.
type VersionCache = Option<(PathBuf, u64, i64, i64, Option<String>)>;
static MAIN_VERSION: Mutex<VersionCache> = Mutex::new(None);

/// Main_MiSTer's version, as its System Settings page shows it
/// (`"MiSTer v%s"` with `version + 5`): the text after the first
/// `$VER:` of the executable, up to the NUL. Cached until the file's size
/// or modification time changes.
pub fn main_version(exe: &Path) -> Option<String> {
    let meta = std::fs::metadata(exe).ok()?;
    let key = (meta.len(), meta.mtime(), meta.mtime_nsec());
    let mut cache = MAIN_VERSION.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((path, len, sec, nsec, version)) = cache.as_ref()
        && path == exe
        && (*len, *sec, *nsec) == key
    {
        return version.clone();
    }
    let version = std::fs::File::open(exe)
        .and_then(find_version)
        .unwrap_or_else(|e| {
            log::warn!("MiSTer: cannot read {}: {e}", exe.display());
            None
        });
    *cache = Some((exe.to_path_buf(), key.0, key.1, key.2, version.clone()));
    version
}

/// Scans a stream for `$VER:` followed by printable ASCII up to a NUL, in
/// 64 KiB blocks (a match may straddle two blocks).
fn find_version(mut r: impl Read) -> io::Result<Option<String>> {
    const BLOCK: usize = 64 * 1024;
    const KEEP: usize = VER_MARKER.len() + VER_MAX;
    let mut buf = vec![0u8; BLOCK + KEEP];
    let mut have = 0;
    let mut eof = false;
    loop {
        // fill
        while have < buf.len() && !eof {
            let n = r.read(&mut buf[have..])?;
            if n == 0 {
                eof = true;
            }
            have += n;
        }
        let data = &buf[..have];
        let mut from = 0;
        while let Some(p) = data[from..]
            .windows(VER_MARKER.len())
            .position(|w| w == VER_MARKER)
        {
            let start = from + p + VER_MARKER.len();
            let tail = &data[start..];
            match tail.iter().position(|&c| c == 0) {
                Some(end) if end > 0 && end <= VER_MAX => {
                    let v = &tail[..end];
                    if v.iter().all(|c| c.is_ascii_graphic()) {
                        return Ok(Some(String::from_utf8_lossy(v).into_owned()));
                    }
                }
                // the terminator may be in the next block
                None if !eof && tail.len() <= VER_MAX => break,
                _ => {}
            }
            from = start;
        }
        if eof {
            return Ok(None);
        }
        // keep the end of the block: a marker or a version may straddle it
        let keep = have.min(KEEP);
        buf.copy_within(have - keep..have, 0);
        have = keep;
    }
}

/// `/MiSTer.version`, as Main reads it: `fread(str, 6, 1, f)`, so the
/// first 6 bytes, nothing when the file is shorter.
pub fn linux_version(roots: &Roots) -> Option<String> {
    let data = std::fs::read(roots.root.join("MiSTer.version")).ok()?;
    let v = data.get(..6)?;
    Some(String::from_utf8_lossy(v).into_owned())
}

/// `/proc/sys/kernel/{osrelease,version,hostname}`.
pub fn kernel_info(roots: &Roots) -> KernelInfo {
    let k = roots.proc_dir.join("sys/kernel");
    KernelInfo {
        release: read_line(&k.join("osrelease")),
        version: read_line(&k.join("version")),
        hostname: read_line(&k.join("hostname")),
    }
}

/// `/proc/cpuinfo` (ARM layout: per-processor blocks, then `Hardware`)
/// and cpufreq.
pub fn cpu_info(roots: &Roots) -> CpuInfo {
    let mut info = read_small(&roots.proc_dir.join("cpuinfo"))
        .map(|s| parse_cpuinfo(&s))
        .unwrap_or_default();
    let freq = roots.sys.join("devices/system/cpu/cpu0/cpufreq");
    let khz = |f: &str| read_line(&freq.join(f)).and_then(|s| s.trim().parse().ok());
    info.cur_freq_khz = khz("scaling_cur_freq");
    info.max_freq_khz = khz("cpuinfo_max_freq");
    info
}

/// Parses `/proc/cpuinfo`.
pub fn parse_cpuinfo(text: &str) -> CpuInfo {
    let mut info = CpuInfo::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "processor" => info.count += 1,
            "model name" if info.model.is_none() => info.model = Some(value.to_owned()),
            "Hardware" => info.hardware = Some(value.to_owned()),
            "BogoMIPS" | "bogomips" if info.bogomips.is_none() => {
                info.bogomips = value.parse().ok();
            }
            _ => {}
        }
    }
    info
}

/// Parses `/proc/loadavg`.
pub fn parse_loadavg(text: &str) -> Option<[f32; 3]> {
    let mut it = text.split_whitespace().map(|s| s.parse::<f32>().ok());
    Some([it.next()??, it.next()??, it.next()??])
}

/// Parses `/proc/meminfo`.
pub fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let mut total = None;
    let mut free = None;
    let mut available = None;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let kib = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok());
        match key {
            "MemTotal" => total = kib,
            "MemFree" => free = kib,
            "MemAvailable" => available = kib,
            _ => {}
        }
    }
    let (total_kib, free_kib) = (total?, free?);
    Some(MemInfo {
        total_kib,
        free_kib,
        available_kib: available.unwrap_or(free_kib),
    })
}

/// Parses `/proc/uptime`.
pub fn parse_uptime(text: &str) -> Option<Duration> {
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    (secs.is_finite() && secs >= 0.0).then(|| Duration::from_secs_f64(secs))
}

/// One line of `/proc/self/mounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    pub source: String,
    pub mount_point: String,
    pub fs_type: String,
}

/// Parses `/proc/self/mounts`, decoding the octal escapes (`\040` for a
/// space) of the first three fields.
pub fn parse_mounts(text: &str) -> Vec<MountEntry> {
    fn unescape(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\\'
                && i + 3 < b.len()
                && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
            {
                let v = (b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0');
                out.push(v);
                i += 4;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(' ');
            Some(MountEntry {
                source: unescape(f.next()?),
                mount_point: unescape(f.next()?),
                fs_type: unescape(f.next()?),
            })
        })
        .collect()
}

/// The kind of drive a mount point is, for the drives Main uses.
fn storage_kind(mount_point: &str) -> Option<StorageKind> {
    let usb = mount_point
        .strip_prefix("/media/usb")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
    if mount_point == "/media/fat" {
        Some(StorageKind::Sd)
    } else if usb {
        Some(StorageKind::Usb)
    } else if mount_point == "/media/network"
        || mount_point
            .strip_prefix("/media/fat/")
            .is_some_and(|rest| rest.starts_with("cifs"))
    {
        Some(StorageKind::Network)
    } else {
        None
    }
}

/// `statvfs`: total and available bytes.
fn space(path: &Path) -> io::Result<(u64, u64)> {
    let c = super::cstring(path)?;
    // SAFETY: `c` is a valid path, `buf` a writable statvfs.
    unsafe {
        let mut buf: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut buf) != 0 {
            return Err(io::Error::last_os_error());
        }
        #[allow(clippy::unnecessary_cast)]
        let (frsize, bsize) = (buf.f_frsize as u64, buf.f_bsize as u64);
        #[allow(clippy::unnecessary_cast)]
        Ok((
            (buf.f_blocks as u64).saturating_mul(if frsize != 0 { frsize } else { bsize }),
            (buf.f_bavail as u64).saturating_mul(bsize),
        ))
    }
}

/// The SD card (always, as Main's `statvfs(getRootDir())`), then the USB
/// and network drives mounted where Main looks for games.
pub fn storages(roots: &Roots) -> Vec<StorageInfo> {
    let mounts = read_small(&roots.proc_dir.join("self/mounts"))
        .map(|s| parse_mounts(&s))
        .unwrap_or_default();
    let fs_type = |mp: &str| {
        mounts
            .iter()
            .rev()
            .find(|m| m.mount_point == mp)
            .map(|m| m.fs_type.clone())
    };
    let mut out = Vec::new();
    let mut add = |kind: StorageKind, mp: &str| {
        if out.iter().any(|s: &StorageInfo| s.mount_point == mp) {
            return;
        }
        match space(&roots.map(mp)) {
            Ok((total_bytes, available_bytes)) => out.push(StorageInfo {
                kind,
                mount_point: mp.to_owned(),
                fs_type: fs_type(mp),
                total_bytes,
                available_bytes,
            }),
            Err(e) => log::debug!("MiSTer: statvfs {mp}: {e}"),
        }
    };
    add(StorageKind::Sd, "/media/fat");
    for m in &mounts {
        if let Some(kind) = storage_kind(&m.mount_point)
            && kind != StorageKind::Sd
        {
            add(kind, &m.mount_point);
        }
    }
    out
}

/// Main's "Available space" text (`menu.cpp`, System Settings):
/// `"%llumb"` below 10 GiB, `"%llugb"` above.
pub fn available_space_text(bytes: u64) -> String {
    if bytes < 10 * 1024 * 1024 * 1024 {
        format!("{}mb", bytes / (1024 * 1024))
    } else {
        format!("{}gb", bytes / (1024 * 1024 * 1024))
    }
}

/// Bluetooth adapters (`/sys/class/bluetooth/hciN`, without the
/// `hciN:handle` connection entries), sorted.
pub fn bluetooth_adapters(roots: &Roots) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(roots.sys.join("class/bluetooth"))
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("hci") && !n.contains(':'))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// `/proc/cpuinfo` of a DE10-Nano (kernel 6.x, Cortex-A9).
    const CPUINFO: &str = "processor\t: 0\nmodel name\t: ARMv7 Processor rev 0 (v7l)\n\
BogoMIPS\t: 400.00\nFeatures\t: half thumb fastmult vfp edsp neon vfpv3 tls vfpd32 \n\
CPU implementer\t: 0x41\nCPU architecture: 7\nCPU variant\t: 0x3\nCPU part\t: 0xc09\n\
CPU revision\t: 0\n\nprocessor\t: 1\nmodel name\t: ARMv7 Processor rev 0 (v7l)\n\
BogoMIPS\t: 400.00\nFeatures\t: half thumb fastmult vfp edsp neon vfpv3 tls vfpd32 \n\
CPU implementer\t: 0x41\nCPU architecture: 7\nCPU variant\t: 0x3\nCPU part\t: 0xc09\n\
CPU revision\t: 0\n\nHardware\t: Altera SOCFPGA\nRevision\t: 0000\nSerial\t\t: 0000000000000000\n";

    /// `/proc/self/mounts` of MiSTer Linux with a USB drive and a CIFS share.
    const MOUNTS: &str = "/dev/root / ext4 ro,noatime,nodiratime 0 0\n\
devtmpfs /dev devtmpfs rw,relatime,size=250000k,nr_inodes=62500,mode=755 0 0\n\
proc /proc proc rw,relatime 0 0\n\
tmpfs /tmp tmpfs rw,relatime 0 0\n\
/dev/mmcblk0p1 /media/fat exfat rw,relatime,fmask=0022,dmask=0022,iocharset=utf8,errors=remount-ro 0 0\n\
/dev/sda1 /media/usb0 vfat rw,sync,nodev,noexec,noatime,nodiratime,fmask=0022,dmask=0022 0 0\n\
//nas/My\\040Games /media/fat/cifs cifs rw,relatime,vers=3.1.1 0 0\n\
/dev/sdb1 /media/usb_other ext4 rw 0 0\n";

    fn fake_mister(base: &Path) -> Roots {
        let r = Roots::under(base);
        let w = |p: PathBuf, s: &str| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, s).unwrap();
        };
        w(r.root.join("MiSTer.version"), "260912");
        w(r.proc_dir.join("cpuinfo"), CPUINFO);
        w(r.proc_dir.join("loadavg"), "0.08 0.03 0.01 1/89 1234\n");
        w(
            r.proc_dir.join("meminfo"),
            "MemTotal:         506508 kB\nMemFree:          401234 kB\nMemAvailable:     440000 kB\n",
        );
        w(r.proc_dir.join("uptime"), "12345.67 23456.78\n");
        w(r.proc_dir.join("self/mounts"), MOUNTS);
        w(r.proc_dir.join("sys/kernel/osrelease"), "6.18.38-MiSTer\n");
        w(
            r.proc_dir.join("sys/kernel/version"),
            "#1 SMP PREEMPT Fri Sep 12 00:00:00 UTC 2026\n",
        );
        w(r.proc_dir.join("sys/kernel/hostname"), "MiSTer\n");
        w(
            r.sys.join("module/MiSTer_fb/parameters/mode"),
            "8888 1 1920 1080 7680\n",
        );
        fs::create_dir_all(r.sys.join("class/bluetooth/hci0")).unwrap();
        fs::create_dir_all(r.sys.join("class/bluetooth/hci0:12")).unwrap();
        fs::create_dir_all(r.media.join("usb0")).unwrap();
        fs::create_dir_all(r.media_fat.join("cifs")).unwrap();
        let mut exe = vec![0x7Fu8, b'E', b'L', b'F'];
        exe.extend(std::iter::repeat_n(0xAA, 100_000));
        exe.extend_from_slice(b"$VER:261010\0");
        exe.extend(std::iter::repeat_n(0x55, 1000));
        fs::write(r.media_fat.join("MiSTer"), exe).unwrap();
        r
    }

    #[test]
    fn collects_a_fake_mister() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let i = collect(&r);
        assert_eq!(i.main_version.as_deref(), Some("261010"));
        assert_eq!(i.linux_version.as_deref(), Some("260912"));
        assert_eq!(i.kernel.release.as_deref(), Some("6.18.38-MiSTer"));
        assert_eq!(i.kernel.hostname.as_deref(), Some("MiSTer"));
        assert_eq!(i.misterstation_version, PROGRAM_VERSION_STRING);
        assert_eq!(i.cpu.count, 2);
        assert_eq!(i.cpu.model.as_deref(), Some("ARMv7 Processor rev 0 (v7l)"));
        assert_eq!(i.cpu.hardware.as_deref(), Some("Altera SOCFPGA"));
        assert_eq!(i.cpu.bogomips, Some(400.0));
        assert_eq!(i.cpu.cur_freq_khz, None);
        assert_eq!(i.load, Some([0.08, 0.03, 0.01]));
        assert_eq!(i.temperature_celsius, None);
        let m = i.memory.unwrap();
        assert_eq!(
            (m.total_kib, m.free_kib, m.available_kib),
            (506_508, 401_234, 440_000)
        );
        assert_eq!(i.uptime, Some(Duration::from_secs_f64(12345.67)));
        assert_eq!(i.display.map(|d| (d.width, d.height)), Some((1920, 1080)));
        assert_eq!(i.bluetooth_adapters, ["hci0"]);
        assert_eq!(i.main_root, r.media_fat);
        let kinds: Vec<_> = i
            .storages
            .iter()
            .map(|s| (s.kind, s.mount_point.as_str(), s.fs_type.as_deref()))
            .collect();
        assert_eq!(
            kinds,
            [
                (StorageKind::Sd, "/media/fat", Some("exfat")),
                (StorageKind::Usb, "/media/usb0", Some("vfat")),
                (StorageKind::Network, "/media/fat/cifs", Some("cifs")),
            ]
        );
        assert!(i.storages[0].total_bytes > 0);
        assert_eq!(i.network.hostname.as_deref(), Some("MiSTer"));
    }

    #[test]
    fn missing_sources_give_nothing() {
        let t = tempfile::tempdir().unwrap();
        let r = Roots::under(t.path());
        let i = collect(&r);
        assert_eq!(i.main_version, None);
        assert_eq!(i.linux_version, None);
        assert_eq!(i.kernel, KernelInfo::default());
        assert_eq!(i.cpu, CpuInfo::default());
        assert_eq!(
            (i.load, i.memory, i.uptime, i.display),
            (None, None, None, None)
        );
        assert!(i.storages.is_empty());
        assert!(i.bluetooth_adapters.is_empty());
        // Main reads exactly 6 bytes
        fs::write(r.root.join("MiSTer.version"), "2609").unwrap();
        assert_eq!(linux_version(&r), None);
        fs::write(r.root.join("MiSTer.version"), "260912\n").unwrap();
        assert_eq!(linux_version(&r).as_deref(), Some("260912"));
    }

    #[test]
    fn version_scan_across_blocks_and_cache() {
        // the marker and the version straddle the 64 KiB block boundary
        for shift in 0..20 {
            let mut data = vec![0u8; 64 * 1024 - 8 + shift];
            data.extend_from_slice(b"$VER:250101\0tail");
            assert_eq!(
                find_version(&data[..]).unwrap().as_deref(),
                Some("250101"),
                "shift {shift}"
            );
        }
        assert_eq!(find_version(&b"$VER:\0$VER:x\x01\0"[..]).unwrap(), None);
        assert_eq!(find_version(&b"$VER:12"[..]).unwrap(), None);
        assert_eq!(
            find_version(&b"x$VER:1\0"[..]).unwrap().as_deref(),
            Some("1")
        );
        assert_eq!(find_version(&b""[..]).unwrap(), None);

        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("MiSTer");
        fs::write(&exe, b"..$VER:261010\0..").unwrap();
        assert_eq!(main_version(&exe).as_deref(), Some("261010"));
        // a different size invalidates the cache
        fs::write(&exe, b"..$VER:261111\0...").unwrap();
        assert_eq!(main_version(&exe).as_deref(), Some("261111"));
        assert_eq!(main_version(&t.path().join("missing")), None);
    }

    #[test]
    fn parsers() {
        assert_eq!(parse_loadavg("1 2"), None);
        assert_eq!(parse_meminfo("MemTotal: 10 kB\n"), None);
        assert_eq!(
            parse_meminfo("MemTotal: 10 kB\nMemFree: 4 kB\n").map(|m| m.available_kib),
            Some(4)
        );
        assert_eq!(parse_uptime("x"), None);
        assert_eq!(parse_uptime("-1 0"), None);
        let m = parse_mounts(MOUNTS);
        assert_eq!(m[6].source, "//nas/My Games");
        assert_eq!(m[0].fs_type, "ext4");
        assert_eq!(parse_mounts("a\\04 b c")[0].source, "a\\04");
        assert_eq!(storage_kind("/media/usb_other"), None);
        assert_eq!(storage_kind("/media/usb"), None);
        assert_eq!(storage_kind("/media/usb12"), Some(StorageKind::Usb));
        assert_eq!(storage_kind("/media/network"), Some(StorageKind::Network));
        assert_eq!(
            storage_kind("/media/fat/cifs_2"),
            Some(StorageKind::Network)
        );
        assert_eq!(storage_kind("/media/fatter"), None);
    }

    #[test]
    fn mains_available_space_text() {
        assert_eq!(available_space_text(0), "0mb");
        assert_eq!(available_space_text(5 * 1024 * 1024 * 1024 + 1), "5120mb");
        assert_eq!(available_space_text(10 * 1024 * 1024 * 1024), "10gb");
        assert_eq!(available_space_text(29_700_000_000), "27gb");
    }
}
