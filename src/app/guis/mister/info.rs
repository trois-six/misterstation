//! INFORMATION (SYSTEM SETTINGS, and the main menu of the Kid and Kiosk
//! modes): Batocera's system information screen on MiSTer. Versions (MiSTerStation,
//! Main_MiSTer, the Linux image, the kernel), CPU, load, temperature,
//! memory, uptime, display, drives, network and Bluetooth adapters, read
//! once when the screen opens (`info::collect`, on the background worker), then
//! CREATE A SUPPORT FILE ([`support`](super::support)).
//!
//! Cost: nothing until opened; then about 15 procfs/sysfs reads, one
//! `statvfs` per drive and, the first time only, a scan of Main's
//! executable for its version (cached by size and modification time).

use std::sync::Arc;
use std::time::Duration;

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::info::{self, StorageKind, SystemInfo, available_space_text};
use crate::app::mister::system::net::{LinkKind, MainNet};
use crate::core::locale::{self, n_, tr};
use crate::core::utils::string_util::to_upper;

/// Collects what the screen shows (the real system, or a fake in tests).
pub type InfoSource = Arc<dyn Fn() -> SystemInfo + Send + Sync>;

/// Opens INFORMATION (the menu entry).
pub fn open() {
    open_with(Arc::new(|| info::collect(&Roots::system())));
}

/// Opens INFORMATION with `source`.
pub fn open_with(source: InfoSource) {
    Loaded::open(
        tr("INFORMATION"),
        move || source(),
        |s, info, _| build(s, &info),
    );
}

const UNKNOWN: &str = n_("UNKNOWN");

/// `1d 02:03`-style uptime: days, hours and minutes.
pub fn uptime_text(uptime: Duration) -> String {
    let minutes = uptime.as_secs() / 60;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if days > 0 {
        format!("{days}D {hours:02}:{minutes:02}")
    } else {
        format!("{hours:02}:{minutes:02}")
    }
}

/// `2 x ARMv7 Processor rev 0 (v7l) @ 800 MHz`.
pub fn cpu_text(info: &SystemInfo) -> String {
    let cpu = &info.cpu;
    let mut s = format!(
        "{} X {}",
        cpu.count,
        cpu.model.as_deref().unwrap_or(tr(UNKNOWN))
    );
    if let Some(khz) = cpu.cur_freq_khz.or(cpu.max_freq_khz) {
        s.push_str(&format!(" @ {} MHZ", khz / 1000));
    }
    to_upper(&s)
}

fn space_text(available: u64, total: u64) -> String {
    to_upper(&locale::fmt(
        tr("{} FREE OF {}"),
        &[
            &available_space_text(available),
            &available_space_text(total),
        ],
    ))
}

fn build(s: &mut GuiSettings, info: &SystemInfo) {
    let add = |s: &mut GuiSettings, label: &str, description: &str, value: &str| {
        system_screen::add_info(s, label, description, value);
    };
    let unknown = || tr(UNKNOWN).to_owned();
    let or_unknown = |v: &Option<String>| v.clone().unwrap_or_else(unknown);

    s.add_group(tr("VERSIONS"));
    add(
        s,
        "MISTERSTATION",
        &to_upper(&locale::fmt(tr("BUILT {}"), &[&info.misterstation_built])),
        &to_upper(info.misterstation_version),
    );
    add(s, "MAIN_MISTER", "", &or_unknown(&info.main_version));
    add(s, "LINUX", "", &or_unknown(&info.linux_version));
    add(s, tr("KERNEL"), "", &or_unknown(&info.kernel.release));

    s.add_group(tr("SYSTEM"));
    add(s, "CPU", "", &cpu_text(info));
    let load = info
        .load
        .map_or_else(unknown, |l| format!("{:.2} {:.2} {:.2}", l[0], l[1], l[2]));
    add(s, tr("LOAD"), "", &load);
    let temperature = info
        .temperature_celsius
        .map_or_else(|| tr("N/A").to_owned(), |t| format!("{t:.0} C"));
    add(s, tr("TEMPERATURE"), "", &temperature);
    let memory = info.memory.map_or_else(unknown, |m| {
        locale::fmt(
            tr("{} MB FREE OF {} MB"),
            &[&(m.available_kib / 1024), &(m.total_kib / 1024)],
        )
    });
    add(s, tr("MEMORY"), "", &memory);
    let uptime = info.uptime.map_or_else(unknown, uptime_text);
    add(s, tr("UPTIME"), "", &uptime);
    let display = info
        .display
        .map_or_else(unknown, |m| format!("{}X{}", m.width, m.height));
    add(s, tr("DISPLAY"), "", &display);

    s.add_group(tr("STORAGE"));
    for d in &info.storages {
        let label = match d.kind {
            StorageKind::Sd => tr("SD CARD").to_owned(),
            StorageKind::Usb => format!("USB {}", d.mount_point.trim_start_matches("/media/usb")),
            StorageKind::Network => tr("NETWORK SHARE").to_owned(),
        };
        let mut description = to_upper(&d.mount_point);
        if let Some(fs) = &d.fs_type {
            description.push_str(&format!(", {}", to_upper(fs)));
        }
        if info.main_root.to_string_lossy() == d.mount_point {
            description.push_str(", ");
            description.push_str(tr("MISTER STORAGE"));
        }
        add(
            s,
            &label,
            &description,
            &space_text(d.available_bytes, d.total_bytes),
        );
    }

    s.add_group(tr("NETWORK"));
    let net = &info.network;
    add(s, tr("HOSTNAME"), "", &or_unknown(&net.hostname));
    let ip = net.main_ip().map_or_else(
        || tr("NOT CONNECTED").to_owned(),
        |(kind, ip)| {
            let via = match kind {
                MainNet::Ethernet => "ETHERNET",
                MainNet::Wireless => "WI-FI",
            };
            format!("{ip} ({via})")
        },
    );
    add(s, tr("IP ADDRESS"), "", &ip);
    for iface in &net.interfaces {
        if iface.kind == LinkKind::Loopback {
            continue;
        }
        let state = if iface.is_connected() {
            match iface.speed_mbps {
                Some(speed) => locale::fmt(tr("CONNECTED, {} MB/S"), &[&speed]),
                None => tr("CONNECTED").to_owned(),
            }
        } else {
            tr("NOT CONNECTED").to_owned()
        };
        let mac = iface
            .mac
            .as_deref()
            .map_or_else(String::new, |m| format!("MAC {}", to_upper(m)));
        add(s, &to_upper(&iface.name), &mac, &state);
    }
    if let Some((iface, gw)) = &net.gateway {
        add(s, tr("GATEWAY"), &to_upper(iface), &gw.to_string());
    }
    if !net.dns.is_empty() {
        let dns: Vec<String> = net.dns.iter().map(ToString::to_string).collect();
        add(s, "DNS", "", &dns.join(", "));
    }

    s.add_group(tr("BLUETOOTH"));
    let adapters = if info.bluetooth_adapters.is_empty() {
        tr("NONE").to_owned()
    } else {
        to_upper(&info.bluetooth_adapters.join(", "))
    };
    add(s, tr("ADAPTERS"), "", &adapters);

    s.add_group(tr("TOOLS"));
    super::support::add_row(s);
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::path::PathBuf;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::command::FbFormat;
    use crate::app::mister::framebuffer::FbMode;
    use crate::app::mister::system::info::{CpuInfo, KernelInfo, MemInfo, StorageInfo};
    use crate::app::mister::system::net::{Interface, Ipv4Net, NetStatus};

    fn fake() -> SystemInfo {
        SystemInfo {
            main_version: Some("261010".into()),
            linux_version: Some("260912".into()),
            kernel: KernelInfo {
                release: Some("6.18.0-MiSTer".into()),
                version: None,
                hostname: Some("MiSTer".into()),
            },
            misterstation_version: "1.0",
            misterstation_built: "Nov  1 2026",
            cpu: CpuInfo {
                count: 2,
                model: Some("ARMv7 Processor rev 0 (v7l)".into()),
                hardware: None,
                bogomips: None,
                cur_freq_khz: Some(800_000),
                max_freq_khz: None,
            },
            load: Some([0.1, 0.25, 0.5]),
            temperature_celsius: None,
            memory: Some(MemInfo {
                total_kib: 511 * 1024,
                free_kib: 100 * 1024,
                available_kib: 300 * 1024,
            }),
            main_root: PathBuf::from("/media/fat"),
            storages: vec![StorageInfo {
                kind: StorageKind::Sd,
                mount_point: "/media/fat".into(),
                fs_type: Some("exfat".into()),
                total_bytes: 64 << 30,
                available_bytes: 20 << 30,
            }],
            uptime: Some(Duration::from_secs(93_780)),
            display: Some(FbMode {
                format: FbFormat::Rgb565,
                rb: false,
                width: 1920,
                height: 1080,
                stride: 3840,
            }),
            bluetooth_adapters: vec![],
            network: NetStatus {
                hostname: Some("MiSTer".into()),
                interfaces: vec![Interface {
                    name: "eth0".into(),
                    index: 2,
                    kind: LinkKind::Ethernet,
                    mac: Some("02:03:04:05:06:07".into()),
                    operstate: Some("up".into()),
                    carrier: Some(true),
                    speed_mbps: Some(1000),
                    ipv4: vec![Ipv4Net {
                        addr: Ipv4Addr::new(192, 168, 1, 20),
                        prefix: 24,
                    }],
                }],
                gateway: Some(("eth0".into(), Ipv4Addr::new(192, 168, 1, 1))),
                dns: vec![],
            },
        }
    }

    #[test]
    fn shows_every_item() {
        let _env = Env::new();
        open_with(Arc::new(fake));
        let gui = wait_for_menu("INFORMATION");
        assert_eq!(
            labels(&gui),
            [
                "MISTERSTATION",
                "MAIN_MISTER",
                "LINUX",
                "KERNEL",
                "CPU",
                "LOAD",
                "TEMPERATURE",
                "MEMORY",
                "UPTIME",
                "DISPLAY",
                "SD CARD",
                "HOSTNAME",
                "IP ADDRESS",
                "ETH0",
                "GATEWAY",
                "ADAPTERS",
                "CREATE A SUPPORT FILE",
            ]
        );
        assert_eq!(value(&gui, "MAIN_MISTER"), "261010");
        assert_eq!(
            value(&gui, "CPU"),
            "2 X ARMV7 PROCESSOR REV 0 (V7L) @ 800 MHZ"
        );
        assert_eq!(value(&gui, "TEMPERATURE"), "N/A");
        assert_eq!(value(&gui, "MEMORY"), "300 MB FREE OF 511 MB");
        assert_eq!(value(&gui, "UPTIME"), "1D 02:03");
        assert_eq!(value(&gui, "DISPLAY"), "1920X1080");
        assert_eq!(
            row(&gui, "SD CARD"),
            [
                "SD CARD",
                "/MEDIA/FAT, EXFAT, MISTER STORAGE",
                "20GB FREE OF 64GB"
            ]
        );
        assert_eq!(value(&gui, "IP ADDRESS"), "192.168.1.20 (ETHERNET)");
        assert_eq!(
            row(&gui, "ETH0"),
            ["ETH0", "MAC 02:03:04:05:06:07", "CONNECTED, 1000 MB/S"]
        );
        assert_eq!(value(&gui, "ADAPTERS"), "NONE");
    }

    #[test]
    fn uptime_format() {
        assert_eq!(uptime_text(Duration::from_secs(59)), "00:00");
        assert_eq!(uptime_text(Duration::from_secs(3_660)), "01:01");
        assert_eq!(
            uptime_text(Duration::from_secs(2 * 86_400 + 60)),
            "2D 00:01"
        );
    }
}
