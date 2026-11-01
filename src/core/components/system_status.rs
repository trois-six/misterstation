//! Battery and network state for the `batocera` theme dialect
//! (`batteryIcon`, `batteryText`, `networkIcon` elements and the
//! `{global:battery}`, `{global:batteryLevel}`, `{global:network}`
//! bindings; Batocera's `Utils::Platform::queryBatteryInformation` /
//! `queryIPAddress`).
//!
//! Not an ES file. Read on demand only (nothing runs unless a theme shows
//! one of these elements or binds one of these values) and cached for a
//! few seconds: a reading is one or two small files of `/sys` or `/proc`
//! (no SD card access), done on the UI thread when frames run anyway, so
//! an idle screen never wakes up for them.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// How long a reading is reused.
const TTL: Duration = Duration::from_secs(10);

/// `BatteryInformation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatteryInfo {
    pub has_battery: bool,
    /// 0-100.
    pub level: i32,
    pub is_charging: bool,
}

thread_local! {
    static BATTERY: Cell<Option<(Instant, BatteryInfo)>> = const { Cell::new(None) };
    static NETWORK: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
}

/// Reads the first battery of `root` (`/sys/class/power_supply`): a
/// `type` of `Battery` with a `capacity`.
pub fn read_battery(root: &str) -> BatteryInfo {
    let Ok(dir) = std::fs::read_dir(root) else {
        return BatteryInfo::default();
    };
    let mut names: Vec<_> = dir.filter_map(|e| e.ok().map(|e| e.path())).collect();
    names.sort();
    for path in names {
        let read = |f: &str| std::fs::read_to_string(path.join(f)).ok();
        if read("type").is_none_or(|t| t.trim() != "Battery") {
            continue;
        }
        let Some(capacity) = read("capacity").and_then(|c| c.trim().parse::<i32>().ok()) else {
            continue;
        };
        let status = read("status").unwrap_or_default();
        return BatteryInfo {
            has_battery: true,
            level: capacity.clamp(0, 100),
            is_charging: matches!(status.trim(), "Charging" | "Full"),
        };
    }
    BatteryInfo::default()
}

/// Whether `/proc/net/route` text has a default route (destination 0 on an
/// interface that is up).
pub fn has_default_route(route: &str) -> bool {
    route.lines().skip(1).any(|line| {
        let mut f = line.split_whitespace();
        let (_iface, dest) = (f.next(), f.next());
        let flags = f.nth(1).and_then(|x| u32::from_str_radix(x, 16).ok());
        dest == Some("00000000") && flags.is_some_and(|fl| fl & 1 != 0)
    })
}

/// The battery state, cached for a few seconds.
pub fn battery() -> BatteryInfo {
    BATTERY.with(|c| match c.get() {
        Some((at, info)) if at.elapsed() < TTL => info,
        _ => {
            let info = read_battery("/sys/class/power_supply");
            c.set(Some((Instant::now(), info)));
            info
        }
    })
}

/// Whether the device is connected to a network (a default route),
/// cached for a few seconds.
pub fn network_connected() -> bool {
    NETWORK.with(|c| match c.get() {
        Some((at, up)) if at.elapsed() < TTL => up,
        _ => {
            let up = std::fs::read_to_string("/proc/net/route")
                .map(|r| has_default_route(&r))
                .unwrap_or(false);
            c.set(Some((Instant::now(), up)));
            up
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_from_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(read_battery(root.to_str().unwrap()), BatteryInfo::default());
        std::fs::create_dir(root.join("AC")).unwrap();
        std::fs::write(root.join("AC/type"), "Mains\n").unwrap();
        std::fs::create_dir(root.join("BAT0")).unwrap();
        std::fs::write(root.join("BAT0/type"), "Battery\n").unwrap();
        std::fs::write(root.join("BAT0/capacity"), "57\n").unwrap();
        std::fs::write(root.join("BAT0/status"), "Charging\n").unwrap();
        assert_eq!(
            read_battery(root.to_str().unwrap()),
            BatteryInfo {
                has_battery: true,
                level: 57,
                is_charging: true
            }
        );
    }

    #[test]
    fn default_route() {
        let header = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n";
        assert!(!has_default_route(header));
        assert!(has_default_route(&format!(
            "{header}eth0\t00000000\t0101A8C0\t0003\t0\t0\t0\t00000000\n"
        )));
        assert!(!has_default_route(&format!(
            "{header}eth0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\n"
        )));
    }
}
