//! Native wpa_supplicant control client (wave 3 of the system
//! integration: Wi-Fi).
//!
//! MiSTer Linux starts wpa_supplicant 2.9 from `/etc/network/interfaces`
//! (`pre-up` of `wlan0`/`wlan1`, only when
//! `/media/fat/linux/wpa_supplicant.conf` exists) with
//! `-s -B -P /run/wpa_supplicant.<if>.pid -i <if> -D nl80211,wext -c
//! /media/fat/linux/wpa_supplicant.conf`. The file is on the exFAT card, so
//! it survives Linux updates; wpa_supplicant rewrites it itself on
//! `SAVE_CONFIG` (`<file>.tmp`, then `rename`).
//!
//! Everything goes through the daemon's control socket, a Unix datagram
//! socket at `<ctrl_interface>/<if>` (`/run/wpa_supplicant/wlan0`):
//!
//! * [`WpaCtrl`]: one connection, bound to an abstract-namespace address
//!   (no file to clean up), request/reply as `wpa_ctrl_request` does it
//!   (unsolicited `<N>...` messages received while waiting for a reply are
//!   queued as events), `ATTACH`/`DETACH`.
//! * [`WpaRequest`]: the commands (scan, results, networks list, add,
//!   select, enable, remove, status, signal, country, `SAVE_CONFIG`...)
//!   and the parsers of their replies; [`parse_event`] for the events.
//! * [`start`]: starts wpa_supplicant when it is not running, by exec'ing
//!   its binary with the arguments of `/etc/network/interfaces` (never a
//!   script), after writing the first configuration when there is none.
//! * [`WifiMonitor`]: what the Wi-Fi menu opens: a [`Worker`] that sleeps
//!   on the attached control socket, a command queue (`eventfd`) and an
//!   rtnetlink socket (adapter plugged in, address from DHCP), runs the
//!   menu's [`WifiCommand`]s and posts a [`WifiState`] after each burst.
//!   It also keeps NETWORK SETTINGS's network status ([`NetStatus`], a
//!   new snapshot after each burst of rtnetlink events), so the whole
//!   screen has one worker thread.
//!
//! Cost: nothing until the Wi-Fi menu opens. While it is open: one thread
//! (64 KiB stack), one control socket with a 4 KiB reply buffer, one
//! `eventfd`, one netlink socket (8 KiB), no timer. A scan costs radio
//! time; its results (2 to 4 KB) are parsed once per scan. Saving writes
//! the 200-byte configuration once per change.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::net::Ipv4Addr;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::core::sys::EventFd;
use crate::core::utils::c_num::atoi;

use super::Roots;
use super::atomic::write_atomic;
use super::net::{self, NetStatus, NetlinkSocket};
use super::netconfig::{SystemOps, daemon_pid, valid_interface};
use super::worker::{Ready, Source, Waker, Worker, WorkerContext};

/// The daemon binary (`/usr/sbin/wpa_supplicant` in the release image).
pub const WPA_SUPPLICANT: &str = "/usr/sbin/wpa_supplicant";
/// The configuration, relative to `/media/fat`.
pub const CONFIG: &str = "linux/wpa_supplicant.conf";
/// The configuration while Wi-Fi is turned off, relative to `/media/fat`.
/// Not `_wpa_supplicant.conf`: the release ships a template under that
/// name, which every Linux update copies over the user's networks.
pub const CONFIG_DISABLED: &str = "linux/wpa_supplicant.conf.disabled";
/// `ctrl_interface` written by MiSTer's template and `wifi.sh`.
pub const DEFAULT_CTRL_DIR: &str = "/run/wpa_supplicant";
/// The largest reply (`reply_size` of the 2.9 control interface).
pub const REPLY_SIZE: usize = 4096;
/// How long a request waits for its reply (`wpa_ctrl_request`'s 10 s).
pub const REQUEST_TIMEOUT_MS: i32 = 10_000;
/// The reply timeout while a menu is closing.
const CLEANUP_TIMEOUT_MS: i32 = 2_000;
/// How long a daemon without control socket gets to exit.
const TERMINATE_TIMEOUT_MS: i32 = 3_000;
/// Events kept while a request waits for its reply.
const MAX_QUEUED_EVENTS: usize = 64;
/// Commands kept until the worker runs them.
const MAX_QUEUED_COMMANDS: usize = 32;
/// Notices kept in [`WifiState::notices`].
pub const MAX_NOTICES: usize = 8;
/// Longest SSID (IEEE 802.11).
pub const SSID_MAX: usize = 32;

/// The configuration file.
pub fn config_path(roots: &Roots) -> PathBuf {
    roots.media_fat.join(CONFIG)
}

/// The configuration file while Wi-Fi is off.
pub fn disabled_config_path(roots: &Roots) -> PathBuf {
    roots.media_fat.join(CONFIG_DISABLED)
}

/// `-P` of `/etc/network/interfaces`.
pub fn pid_file(iface: &str) -> String {
    format!("/run/wpa_supplicant.{iface}.pid")
}

/// The arguments `/etc/network/interfaces` gives wpa_supplicant.
pub fn daemon_args(iface: &str, config: &Path, pid_file: &Path) -> Vec<String> {
    vec![
        "-s".into(),
        "-B".into(),
        "-P".into(),
        pid_file.display().to_string(),
        "-i".into(),
        iface.into(),
        "-D".into(),
        "nl80211,wext".into(),
        "-c".into(),
        config.display().to_string(),
    ]
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// A failed Wi-Fi operation. Never carries a key.
#[derive(Debug)]
pub enum WpaError {
    /// The socket or a file failed (`TimedOut` when the daemon did not
    /// answer, `ConnectionRefused` when it is gone).
    Io(io::Error),
    /// The daemon answered something else than expected (`FAIL`...). The
    /// command is shortened so no key is kept.
    Failed { command: String, reply: String },
    /// A value the daemon or its file would refuse.
    Invalid(&'static str),
    /// No wireless interface.
    NoInterface,
    /// wpa_supplicant does not answer on its control socket.
    NotRunning,
    /// The worker is being stopped.
    Stopped,
}

impl fmt::Display for WpaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WpaError::Io(e) => write!(f, "{e}"),
            WpaError::Failed { command, reply } => write!(f, "{command}: {reply}"),
            WpaError::Invalid(why) => write!(f, "invalid value: {why}"),
            WpaError::NoInterface => write!(f, "no Wi-Fi adapter"),
            WpaError::NotRunning => write!(f, "wpa_supplicant is not running"),
            WpaError::Stopped => write!(f, "stopped"),
        }
    }
}

impl std::error::Error for WpaError {}

impl From<io::Error> for WpaError {
    fn from(e: io::Error) -> Self {
        WpaError::Io(e)
    }
}

impl WpaError {
    /// Whether the connection to the daemon is lost.
    pub fn is_disconnect(&self) -> bool {
        matches!(self, WpaError::NotRunning)
            || matches!(self, WpaError::Io(e) if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::NotFound
                    | io::ErrorKind::NotConnected
                    | io::ErrorKind::TimedOut
            ))
    }
}

/// The command as kept in errors and logs: `SET_NETWORK <id> <name>`
/// without its value (a key).
pub fn redact(command: &str) -> String {
    if command.starts_with("SET_NETWORK ") {
        command.splitn(4, ' ').take(3).collect::<Vec<_>>().join(" ")
    } else {
        command.to_owned()
    }
}

// ---------------------------------------------------------------------------
// Text encodings
// ---------------------------------------------------------------------------

/// `printf_encode` (hostap `utils/common.c`): how the control interface
/// prints SSIDs (`wpa_ssid_txt`). `"`, `\`, ESC, `\n`, `\r`, `\t` are
/// backslash-escaped, other bytes outside 32..=126 are `\xNN`.
pub fn printf_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len());
    for &b in data {
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            0x1b => s.push_str("\\e"),
            b'\n' => s.push_str("\\n"),
            b'\r' => s.push_str("\\r"),
            b'\t' => s.push_str("\\t"),
            32..=126 => s.push(b as char),
            _ => s.push_str(&format!("\\x{b:02x}")),
        }
    }
    s
}

fn hex_digit(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// `printf_decode`: the inverse of [`printf_encode`], also accepting
/// `\xN` (one digit) and octal `\NNN`; an unknown escape drops the
/// backslash.
pub fn printf_decode(text: &str) -> Vec<u8> {
    let s = text.as_bytes();
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'\\' {
            out.push(s[i]);
            i += 1;
            continue;
        }
        i += 1;
        let Some(&c) = s.get(i) else { break };
        match c {
            b'\\' | b'"' => {
                out.push(c);
                i += 1;
            }
            b'n' => {
                out.push(b'\n');
                i += 1;
            }
            b'r' => {
                out.push(b'\r');
                i += 1;
            }
            b't' => {
                out.push(b'\t');
                i += 1;
            }
            b'e' => {
                out.push(0x1b);
                i += 1;
            }
            b'x' => {
                i += 1;
                let hi = s.get(i).copied().and_then(hex_digit);
                let lo = s.get(i + 1).copied().and_then(hex_digit);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push(h << 4 | l);
                        i += 2;
                    }
                    (Some(h), None) => {
                        out.push(h);
                        i += 1;
                    }
                    _ => {}
                }
            }
            b'0'..=b'7' => {
                let mut val = u32::from(c - b'0');
                i += 1;
                for _ in 0..2 {
                    match s.get(i) {
                        Some(&d @ b'0'..=b'7') => {
                            val = val * 8 + u32::from(d - b'0');
                            i += 1;
                        }
                        _ => break,
                    }
                }
                out.push(val as u8);
            }
            _ => {}
        }
    }
    out
}

/// Lower-case hexadecimal, the unquoted form of `ssid` the daemon accepts
/// for any byte string.
pub fn hex_encode(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// Replies
// ---------------------------------------------------------------------------

/// The security of a scanned network, from its flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    Wep,
    /// WPA/WPA2 personal; `sae`: WPA3 (SAE) offered too.
    Psk {
        sae: bool,
    },
    /// WPA3 personal only.
    Sae,
    /// 802.1X: not configurable from the menus.
    Enterprise,
    /// Opportunistic wireless encryption: not configurable either.
    Owe,
}

impl Security {
    /// Whether the menus can join it (open, WPA personal, WPA3 personal).
    pub fn is_supported(self) -> bool {
        matches!(self, Security::Open | Security::Psk { .. } | Security::Sae)
    }

    /// Whether joining asks for a passphrase.
    pub fn needs_key(self) -> bool {
        !matches!(self, Security::Open)
    }
}

/// The security from scan flags such as `[WPA2-PSK+SAE-CCMP][ESS]`
/// (`[<proto>-<key mgmt>+...-<cipher>]`, `[WEP]`).
pub fn classify_flags(flags: &str) -> Security {
    let (mut psk, mut sae, mut eap, mut owe, mut wpa, mut wep) =
        (false, false, false, false, false, false);
    for token in flags.split(['[', ']']).filter(|t| !t.is_empty()) {
        if token == "WEP" {
            wep = true;
            continue;
        }
        let Some((proto, rest)) = token.split_once('-') else {
            continue;
        };
        if !matches!(proto, "WPA" | "WPA2" | "RSN" | "OSEN") {
            continue;
        }
        wpa = true;
        let key_mgmt = rest.rsplit_once('-').map_or(rest, |(k, _)| k);
        for k in key_mgmt.split('+') {
            if k.contains("PSK") {
                psk = true;
            } else if k.contains("SAE") {
                sae = true;
            } else if k.contains("EAP") || k == "OSEN" || k.starts_with("FILS") {
                eap = true;
            } else if k.contains("OWE") {
                owe = true;
            }
        }
    }
    if psk {
        Security::Psk { sae }
    } else if sae {
        Security::Sae
    } else if eap || (wpa && !owe) {
        Security::Enterprise
    } else if owe {
        Security::Owe
    } else if wep {
        Security::Wep
    } else {
        Security::Open
    }
}

/// A line of `SCAN_RESULTS`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanResult {
    pub bssid: String,
    /// MHz.
    pub frequency: u32,
    /// dBm with nl80211 (a positive quality with old wext drivers).
    pub signal: i32,
    pub flags: String,
    /// The SSID bytes (decoded from the escaped text).
    pub ssid: Vec<u8>,
}

impl ScanResult {
    pub fn security(&self) -> Security {
        classify_flags(&self.flags)
    }

    /// A hidden network (empty or all-zero SSID).
    pub fn is_hidden(&self) -> bool {
        self.ssid.iter().all(|&b| b == 0)
    }

    /// The SSID for display.
    pub fn ssid_text(&self) -> String {
        String::from_utf8_lossy(&self.ssid).into_owned()
    }

    /// The signal as 0 to 100 (see [`signal_quality`]).
    pub fn quality(&self) -> u8 {
        signal_quality(self.signal)
    }
}

/// A signal level as 0 to 100: `2 * (dBm + 100)` clamped (-50 dBm and
/// above is 100, -100 dBm and below 0); positive values (wext quality) are
/// clamped as they are.
pub fn signal_quality(level: i32) -> u8 {
    if level > 0 {
        level.min(100) as u8
    } else {
        (2 * (level + 100)).clamp(0, 100) as u8
    }
}

/// `SCAN_RESULTS`: a header line, then `bssid\tfreq\tsignal\tflags\tssid`.
/// Malformed lines are skipped.
pub fn parse_scan_results(reply: &str) -> Vec<ScanResult> {
    reply
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            let bssid = f.next()?.to_owned();
            let frequency = f.next()?.parse().ok()?;
            let signal = f.next()?.parse().ok()?;
            let flags = f.next()?.to_owned();
            let ssid = printf_decode(f.next().unwrap_or(""));
            Some(ScanResult {
                bssid,
                frequency,
                signal,
                flags,
                ssid,
            })
        })
        .collect()
}

/// One entry per visible SSID, the strongest access point of each,
/// strongest first; hidden networks are left out.
pub fn strongest_per_ssid(results: &[ScanResult]) -> Vec<ScanResult> {
    let mut out: Vec<ScanResult> = Vec::new();
    for r in results.iter().filter(|r| !r.is_hidden()) {
        match out.iter_mut().find(|o| o.ssid == r.ssid) {
            Some(o) => {
                if r.signal > o.signal {
                    *o = r.clone();
                }
            }
            None => out.push(r.clone()),
        }
    }
    out.sort_by(|a, b| b.signal.cmp(&a.signal).then_with(|| a.ssid.cmp(&b.ssid)));
    out
}

/// A configured network (`LIST_NETWORKS`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkEntry {
    pub id: u32,
    pub ssid: Vec<u8>,
    /// `any` unless the network is locked to an access point.
    pub bssid: String,
    pub current: bool,
    pub disabled: bool,
    pub temp_disabled: bool,
}

impl NetworkEntry {
    pub fn ssid_text(&self) -> String {
        String::from_utf8_lossy(&self.ssid).into_owned()
    }
}

/// `LIST_NETWORKS`: a header line, then `id\tssid\tbssid\tflags`.
pub fn parse_list_networks(reply: &str) -> Vec<NetworkEntry> {
    reply
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut f = line.splitn(4, '\t');
            let id = f.next()?.parse().ok()?;
            let ssid = printf_decode(f.next()?);
            let bssid = f.next().unwrap_or("").to_owned();
            let flags = f.next().unwrap_or("");
            Some(NetworkEntry {
                id,
                ssid,
                bssid,
                current: flags.contains("[CURRENT]"),
                disabled: flags.contains("[DISABLED]"),
                temp_disabled: flags.contains("[TEMP-DISABLED]"),
            })
        })
        .collect()
}

/// `wpa_state` of `STATUS`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WpaState {
    #[default]
    Disconnected,
    InterfaceDisabled,
    Inactive,
    Scanning,
    Authenticating,
    Associating,
    Associated,
    FourWayHandshake,
    GroupHandshake,
    Completed,
    Other(String),
}

impl WpaState {
    pub fn parse(s: &str) -> Self {
        match s {
            "DISCONNECTED" => WpaState::Disconnected,
            "INTERFACE_DISABLED" => WpaState::InterfaceDisabled,
            "INACTIVE" => WpaState::Inactive,
            "SCANNING" => WpaState::Scanning,
            "AUTHENTICATING" => WpaState::Authenticating,
            "ASSOCIATING" => WpaState::Associating,
            "ASSOCIATED" => WpaState::Associated,
            "4WAY_HANDSHAKE" => WpaState::FourWayHandshake,
            "GROUP_HANDSHAKE" => WpaState::GroupHandshake,
            "COMPLETED" => WpaState::Completed,
            other => WpaState::Other(other.to_owned()),
        }
    }

    /// Between "connect" and "connected".
    pub fn is_connecting(&self) -> bool {
        matches!(
            self,
            WpaState::Authenticating
                | WpaState::Associating
                | WpaState::Associated
                | WpaState::FourWayHandshake
                | WpaState::GroupHandshake
        )
    }
}

/// `STATUS`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub wpa_state: WpaState,
    pub ssid: Option<Vec<u8>>,
    pub bssid: Option<String>,
    pub frequency: Option<u32>,
    /// The network id in use.
    pub id: Option<u32>,
    /// `WPA2-PSK`, `NONE`, `SAE`...
    pub key_mgmt: Option<String>,
    pub ip_address: Option<Ipv4Addr>,
    /// The adapter's MAC address.
    pub address: Option<String>,
}

impl Status {
    pub fn is_connected(&self) -> bool {
        self.wpa_state == WpaState::Completed
    }
}

/// `STATUS`: `key=value` lines.
pub fn parse_status(reply: &str) -> Status {
    let mut s = Status::default();
    for line in reply.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "wpa_state" => s.wpa_state = WpaState::parse(v),
            "ssid" => s.ssid = Some(printf_decode(v)),
            "bssid" => s.bssid = Some(v.to_owned()),
            "freq" => s.frequency = v.parse().ok(),
            "id" => s.id = v.parse().ok(),
            "key_mgmt" => s.key_mgmt = Some(v.to_owned()),
            "ip_address" => s.ip_address = v.parse().ok(),
            "address" => s.address = Some(v.to_owned()),
            _ => {}
        }
    }
    s
}

/// `SIGNAL_POLL`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Signal {
    /// dBm.
    pub rssi: Option<i32>,
    /// Mb/s.
    pub link_speed: Option<u32>,
    /// dBm; the driver's `9999` (unknown) is `None`.
    pub noise: Option<i32>,
    /// MHz.
    pub frequency: Option<u32>,
}

/// `SIGNAL_POLL`: `RSSI=`, `LINKSPEED=`, `NOISE=`, `FREQUENCY=`...; `None`
/// for `FAIL` (not associated).
pub fn parse_signal_poll(reply: &str) -> Option<Signal> {
    if reply.trim_end() == "FAIL" || !reply.contains('=') {
        return None;
    }
    let mut s = Signal::default();
    for line in reply.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "RSSI" => s.rssi = v.parse().ok(),
            "LINKSPEED" => s.link_speed = v.parse().ok(),
            "NOISE" => s.noise = v.parse().ok().filter(|&n| n != 9999),
            "FREQUENCY" => s.frequency = v.parse().ok(),
            _ => {}
        }
    }
    Some(s)
}

/// An unsolicited message of an attached connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WpaEvent {
    ScanStarted,
    ScanResults,
    ScanFailed,
    /// `CTRL-EVENT-CONNECTED - Connection to <bssid> completed [id=N id_str=]`.
    Connected {
        bssid: String,
        id: Option<u32>,
    },
    /// `CTRL-EVENT-DISCONNECTED bssid=... reason=N [locally_generated=1]`.
    Disconnected {
        bssid: String,
        reason: Option<u16>,
        locally_generated: bool,
    },
    /// `CTRL-EVENT-SSID-TEMP-DISABLED id=N ssid="..." auth_failures=N
    /// duration=N reason=WRONG_KEY`.
    TempDisabled {
        id: u32,
        ssid: Vec<u8>,
        reason: String,
        auth_failures: u32,
    },
    NetworkNotFound,
    AssocReject {
        bssid: String,
    },
    /// `CTRL-EVENT-REGDOM-CHANGE init=... type=... [alpha2=XX]`.
    RegdomChange {
        alpha2: Option<String>,
    },
    Terminating,
    /// Any other message.
    Other(String),
}

impl WpaEvent {
    /// The wrong-key outcome of a connection.
    pub fn is_wrong_key(&self) -> bool {
        matches!(self, WpaEvent::TempDisabled { reason, .. } if reason == "WRONG_KEY")
    }
}

/// The value of `key=` among space-separated fields.
fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split_whitespace()
        .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}

/// `"<level>message"` into its level and event.
pub fn parse_event(msg: &str) -> Option<(u8, WpaEvent)> {
    let (level, text) = msg.strip_prefix('<')?.split_once('>')?;
    let level = level.parse().ok()?;
    let text = text.trim_end_matches(['\n', '\0']);
    let (name, args) = text.split_once(' ').unwrap_or((text, ""));
    let event = match name {
        "CTRL-EVENT-SCAN-STARTED" => WpaEvent::ScanStarted,
        "CTRL-EVENT-SCAN-RESULTS" => WpaEvent::ScanResults,
        "CTRL-EVENT-SCAN-FAILED" => WpaEvent::ScanFailed,
        "CTRL-EVENT-CONNECTED" => {
            let bssid = args
                .split_whitespace()
                .skip_while(|w| *w != "to")
                .nth(1)
                .unwrap_or("")
                .to_owned();
            let id = args
                .split_once("[id=")
                .and_then(|(_, r)| r.split([' ', ']']).next()?.parse().ok());
            WpaEvent::Connected { bssid, id }
        }
        "CTRL-EVENT-DISCONNECTED" => WpaEvent::Disconnected {
            bssid: field(args, "bssid").unwrap_or("").to_owned(),
            reason: field(args, "reason").and_then(|r| r.parse().ok()),
            locally_generated: field(args, "locally_generated") == Some("1"),
        },
        "CTRL-EVENT-SSID-TEMP-DISABLED" => {
            // the SSID is printf-encoded between quotes: a quote inside is
            // escaped, so the first unescaped quote ends it
            let (ssid, rest) = match args.split_once("ssid=\"") {
                Some((_, after)) => {
                    let b = after.as_bytes();
                    let mut end = b.len();
                    let mut i = 0;
                    while i < b.len() {
                        match b[i] {
                            b'\\' => i += 2,
                            b'"' => {
                                end = i;
                                break;
                            }
                            _ => i += 1,
                        }
                    }
                    let end = end.min(after.len());
                    (
                        printf_decode(&after[..end]),
                        after.get(end + 1..).unwrap_or(""),
                    )
                }
                None => (Vec::new(), args),
            };
            WpaEvent::TempDisabled {
                id: field(args, "id").and_then(|v| v.parse().ok()).unwrap_or(0),
                ssid,
                reason: field(rest, "reason").unwrap_or("").to_owned(),
                auth_failures: field(rest, "auth_failures")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
            }
        }
        "CTRL-EVENT-NETWORK-NOT-FOUND" => WpaEvent::NetworkNotFound,
        "CTRL-EVENT-ASSOC-REJECT" => WpaEvent::AssocReject {
            bssid: field(args, "bssid").unwrap_or("").to_owned(),
        },
        "CTRL-EVENT-REGDOM-CHANGE" => WpaEvent::RegdomChange {
            alpha2: field(args, "alpha2").map(str::to_owned),
        },
        "CTRL-EVENT-TERMINATING" => WpaEvent::Terminating,
        _ => WpaEvent::Other(text.to_owned()),
    };
    Some((level, event))
}

// ---------------------------------------------------------------------------
// Configuration file
// ---------------------------------------------------------------------------

/// The data of a configuration line as `wpa_config_get_line` reads it:
/// leading spaces, tabs and CRs skipped, `#` comment lines and blank lines
/// ignored, a `#` cut unless it is before the last double quote, trailing
/// white space removed.
pub fn config_line_data(line: &str) -> Option<&str> {
    let pos = line.trim_start_matches([' ', '\t', '\r']);
    if pos.is_empty() || pos.starts_with('#') || pos.starts_with('\n') {
        return None;
    }
    let sstart = pos
        .find('"')
        .and_then(|i| pos[i + 1..].rfind('"').map(|j| i + 1 + j))
        .unwrap_or(0);
    let end = pos[sstart..].find('#').map_or(pos.len(), |j| sstart + j);
    let data = pos[..end].trim_end_matches(['\n', ' ', '\t', '\r']);
    (!data.is_empty()).then_some(data)
}

/// What the menus need from `wpa_supplicant.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfSummary {
    /// `ctrl_interface=`: without it the daemon has no control socket.
    pub ctrl_interface: Option<String>,
    /// `update_config=1`: without it `SAVE_CONFIG` fails.
    pub update_config: bool,
    /// `country=` (its first two characters, as the daemon keeps them).
    pub country: Option<String>,
    /// `network={` blocks.
    pub networks: usize,
}

/// Reads the global options of a configuration (`network={...}` and other
/// `name={...}` blocks skipped).
pub fn parse_config(text: &str) -> ConfSummary {
    let mut s = ConfSummary::default();
    let mut in_block = false;
    for data in text.lines().filter_map(config_line_data) {
        if in_block {
            if data == "}" {
                in_block = false;
            }
            continue;
        }
        if data.ends_with("={") {
            in_block = true;
            if data == "network={" {
                s.networks += 1;
            }
            continue;
        }
        let Some((name, value)) = data.split_once('=') else {
            continue;
        };
        match name {
            "ctrl_interface" => s.ctrl_interface = Some(value.to_owned()),
            "update_config" => s.update_config = atoi(value) != 0,
            "country" => s.country = value.get(..2).filter(|c| c.len() == 2).map(str::to_owned),
            _ => {}
        }
    }
    s
}

/// The socket directory of a `ctrl_interface` value: `DIR=<dir>
/// [GROUP=<group>]` or the directory itself (`ctrl_iface_unix.c`).
pub fn ctrl_dir(value: &str) -> &str {
    match value.strip_prefix("DIR=") {
        Some(rest) => rest.split_once(" GROUP=").map_or(rest, |(d, _)| d),
        None => value,
    }
}

/// The control socket of `iface`.
pub fn ctrl_socket_path(roots: &Roots, summary: &ConfSummary, iface: &str) -> PathBuf {
    let dir = summary
        .ctrl_interface
        .as_deref()
        .map_or(DEFAULT_CTRL_DIR, ctrl_dir);
    roots.map(dir).join(iface)
}

/// The configuration written when there is none, in the form of MiSTer's
/// template (`_wpa_supplicant.conf`) and `wifi.sh` (`ensure_wpa_conf`):
/// `ctrl_interface`, `update_config=1`, then `country` when known.
pub fn first_time_config(country: Option<&str>) -> String {
    let mut s = format!("ctrl_interface={DEFAULT_CTRL_DIR}\nupdate_config=1\n");
    if let Some(cc) = country {
        s.push_str(&format!("country={cc}\n"));
    }
    s
}

/// Sets the global option `name` to `value`: the first top-level
/// occurrence is replaced and the others removed; without one, the line is
/// inserted after the globals that precede the first block (or first).
/// Everything else is kept.
pub fn set_global(text: &str, name: &str, value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_block = false;
    let mut seen_block = false;
    let mut replaced = false;
    let mut insert_at = 0;
    for line in text.lines() {
        let data = config_line_data(line);
        if in_block {
            if data == Some("}") {
                in_block = false;
            }
            out.push(line.to_owned());
            continue;
        }
        if let Some(d) = data {
            if d.ends_with("={") {
                in_block = true;
                seen_block = true;
            } else if d.split_once('=').is_some_and(|(n, _)| n == name) {
                if !replaced {
                    out.push(format!("{name}={value}"));
                    replaced = true;
                }
                continue;
            } else if !seen_block {
                insert_at = out.len() + 1;
            }
        }
        out.push(line.to_owned());
    }
    if !replaced {
        out.insert(insert_at, format!("{name}={value}"));
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Normalizes a regulatory country: two letters, upper-cased, not `ZZ`
/// (`wifi.sh`'s `is_valid_country_code`).
pub fn normalize_country(code: &str) -> Option<String> {
    let cc = code.trim().to_ascii_uppercase();
    (cc.len() == 2 && cc.bytes().all(|b| b.is_ascii_uppercase()) && cc != "ZZ").then_some(cc)
}

// ---------------------------------------------------------------------------
// Networks to add
// ---------------------------------------------------------------------------

/// How a new network authenticates.
#[derive(Clone, PartialEq, Eq)]
pub enum NetworkKey {
    /// `key_mgmt=NONE`.
    Open,
    /// WPA personal passphrase: 8 to 63 printable ASCII characters.
    Passphrase(String),
    /// A raw 256-bit PSK (64 hexadecimal digits).
    Psk([u8; 32]),
}

impl fmt::Debug for NetworkKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetworkKey::Open => write!(f, "Open"),
            NetworkKey::Passphrase(_) => write!(f, "Passphrase(<redacted>)"),
            NetworkKey::Psk(_) => write!(f, "Psk(<redacted>)"),
        }
    }
}

impl NetworkKey {
    /// A key typed by the user: 64 hexadecimal digits are a raw PSK,
    /// otherwise a passphrase (8 to 63 characters from space to `~`, the
    /// passphrase alphabet of IEEE 802.11i; anything else could not be
    /// written back to the file).
    pub fn parse(input: &str) -> Result<Self, WpaError> {
        if input.len() == 64 && input.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut psk = [0u8; 32];
            for (i, byte) in psk.iter_mut().enumerate() {
                let hi = hex_digit(input.as_bytes()[2 * i]).unwrap_or(0);
                let lo = hex_digit(input.as_bytes()[2 * i + 1]).unwrap_or(0);
                *byte = hi << 4 | lo;
            }
            return Ok(NetworkKey::Psk(psk));
        }
        if !(8..=63).contains(&input.len()) {
            return Err(WpaError::Invalid("a passphrase has 8 to 63 characters"));
        }
        if !input.bytes().all(|b| (32..=126).contains(&b)) {
            return Err(WpaError::Invalid(
                "a passphrase has only printable ASCII characters",
            ));
        }
        Ok(NetworkKey::Passphrase(input.to_owned()))
    }
}

/// A network to add (and connect to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNetwork {
    pub ssid: Vec<u8>,
    pub key: NetworkKey,
    /// Hidden network: probe for it by name (`scan_ssid=1`).
    pub hidden: bool,
    /// Offer WPA3 (SAE) too: the scan said the network supports it.
    pub sae: bool,
}

impl NewNetwork {
    /// For a scanned network.
    pub fn for_scan_result(result: &ScanResult, key: NetworkKey) -> Self {
        let security = result.security();
        Self {
            ssid: result.ssid.clone(),
            key,
            hidden: false,
            sae: matches!(security, Security::Sae | Security::Psk { sae: true }),
        }
    }

    pub fn validate(&self) -> Result<(), WpaError> {
        if self.ssid.is_empty() || self.ssid.len() > SSID_MAX {
            return Err(WpaError::Invalid("an SSID has 1 to 32 bytes"));
        }
        if let NetworkKey::Passphrase(p) = &self.key {
            NetworkKey::parse(p)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Control connection
// ---------------------------------------------------------------------------

/// What a wait for the reply socket returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Ready,
    Timeout,
    Stop,
}

/// `poll(2)` on one descriptor.
fn poll_wait(fd: BorrowedFd<'_>, timeout_ms: i32) -> io::Result<Wait> {
    loop {
        match crate::core::sys::poll_in(fd, timeout_ms) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
            Ok(ready) => return Ok(if ready { Wait::Ready } else { Wait::Timeout }),
        }
    }
}

/// A connection to a wpa_supplicant control socket.
pub struct WpaCtrl {
    sock: UnixDatagram,
    buf: Vec<u8>,
    attached: bool,
    events: VecDeque<String>,
    timeout_ms: i32,
}

impl WpaCtrl {
    /// Connects to the control socket `path`. The client socket is bound
    /// to an abstract address (`misterstation-wpa-<pid>-<n>`) so the
    /// daemon can reply without a file in `/tmp`.
    pub fn open(path: &Path) -> io::Result<Self> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "misterstation-wpa-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let sock = UnixDatagram::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes())?)?;
        sock.connect(path)?;
        sock.set_nonblocking(true)?;
        Ok(Self {
            sock,
            buf: vec![0; REPLY_SIZE],
            attached: false,
            events: VecDeque::new(),
            timeout_ms: REQUEST_TIMEOUT_MS,
        })
    }

    /// The reply timeout of the next requests.
    pub fn set_timeout(&mut self, ms: i32) {
        self.timeout_ms = ms;
    }

    pub fn is_attached(&self) -> bool {
        self.attached
    }

    fn queue_event(&mut self, msg: String) {
        if self.attached {
            if self.events.len() == MAX_QUEUED_EVENTS {
                self.events.pop_front();
            }
            self.events.push_back(msg);
        }
    }

    /// Reads what is already received: events are queued, anything else
    /// is a stale reply (to a request that timed out) and dropped.
    fn drain(&mut self) -> io::Result<()> {
        loop {
            match self.sock.recv(&mut self.buf) {
                Ok(n) => {
                    if n > 0 && self.buf[0] == b'<' {
                        let msg = String::from_utf8_lossy(&self.buf[..n]).into_owned();
                        self.queue_event(msg);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Sends `cmd` and returns the reply, waiting with `wait` (given the
    /// socket and the time left in ms). Unsolicited messages received in
    /// between are queued for [`read_events`](Self::read_events).
    pub fn request_with(
        &mut self,
        cmd: &str,
        wait: &mut dyn FnMut(BorrowedFd<'_>, i32) -> io::Result<Wait>,
    ) -> Result<String, WpaError> {
        self.drain()?;
        self.sock.send(cmd.as_bytes())?;
        let deadline = Instant::now() + Duration::from_millis(self.timeout_ms.max(0) as u64);
        loop {
            match self.sock.recv(&mut self.buf) {
                Ok(n) => {
                    let msg = String::from_utf8_lossy(&self.buf[..n]).into_owned();
                    if msg.starts_with('<') {
                        self.queue_event(msg);
                        continue;
                    }
                    return Ok(msg);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
            let left = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as i32;
            if left == 0 {
                log::warn!("MiSTer: wpa_supplicant did not answer {}", redact(cmd));
                return Err(io::Error::from(io::ErrorKind::TimedOut).into());
            }
            match wait(self.sock.as_fd(), left)? {
                Wait::Ready => {}
                Wait::Timeout => {}
                Wait::Stop => return Err(WpaError::Stopped),
            }
        }
    }

    /// `ATTACH`: subscribe to events.
    pub fn attach(&mut self) -> Result<(), WpaError> {
        self.attached = true;
        if let Err(e) = self.expect_ok("ATTACH") {
            self.attached = false;
            self.events.clear();
            return Err(e);
        }
        Ok(())
    }

    /// `DETACH`.
    pub fn detach(&mut self) -> Result<(), WpaError> {
        let r = self.expect_ok("DETACH");
        self.attached = false;
        self.events.clear();
        r
    }

    /// Appends the pending events (queued and received) to `out`, without
    /// blocking.
    pub fn read_events(&mut self, out: &mut Vec<String>) -> io::Result<()> {
        let r = self.drain();
        out.extend(self.events.drain(..));
        r
    }

    /// Whether events are queued (read them before sleeping again).
    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }
}

impl AsFd for WpaCtrl {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.sock.as_fd()
    }
}

/// The control commands, on top of one request/reply.
pub trait WpaRequest {
    /// Sends a command and returns the reply.
    fn request(&mut self, cmd: &str) -> Result<String, WpaError>;

    /// A command answered `OK`.
    fn expect_ok(&mut self, cmd: &str) -> Result<(), WpaError> {
        let reply = self.request(cmd)?;
        if reply.trim_end() == "OK" {
            Ok(())
        } else {
            Err(WpaError::Failed {
                command: redact(cmd),
                reply: reply.trim_end().to_owned(),
            })
        }
    }

    /// `PING`.
    fn ping(&mut self) -> bool {
        matches!(self.request("PING"), Ok(r) if r.trim_end() == "PONG")
    }

    /// `SCAN`: `true` when started, `false` when one is already running
    /// (`FAIL-BUSY`: its results will come too).
    fn scan(&mut self) -> Result<bool, WpaError> {
        let reply = self.request("SCAN")?;
        match reply.trim_end() {
            "OK" => Ok(true),
            "FAIL-BUSY" => Ok(false),
            other => Err(WpaError::Failed {
                command: "SCAN".into(),
                reply: other.to_owned(),
            }),
        }
    }

    /// `SCAN_RESULTS`.
    fn scan_results(&mut self) -> Result<Vec<ScanResult>, WpaError> {
        Ok(parse_scan_results(&self.request("SCAN_RESULTS")?))
    }

    /// `LIST_NETWORKS`.
    fn list_networks(&mut self) -> Result<Vec<NetworkEntry>, WpaError> {
        Ok(parse_list_networks(&self.request("LIST_NETWORKS")?))
    }

    /// `STATUS`.
    fn status(&mut self) -> Result<Status, WpaError> {
        Ok(parse_status(&self.request("STATUS")?))
    }

    /// `SIGNAL_POLL`; `None` when not associated.
    fn signal_poll(&mut self) -> Result<Option<Signal>, WpaError> {
        Ok(parse_signal_poll(&self.request("SIGNAL_POLL")?))
    }

    /// `ADD_NETWORK` then its `SET_NETWORK`s: SSID in hexadecimal (any
    /// byte), `psk "<passphrase>"` or the raw PSK, `key_mgmt NONE` for an
    /// open network, `scan_ssid 1` for a hidden one, `key_mgmt WPA-PSK SAE`
    /// and `ieee80211w 1` for WPA3 when the daemon supports it. A refused
    /// value removes the half-made network. Returns its id.
    fn add_network(&mut self, net: &NewNetwork) -> Result<u32, WpaError> {
        net.validate()?;
        let reply = self.request("ADD_NETWORK")?;
        let id: u32 = reply.trim_end().parse().map_err(|_| WpaError::Failed {
            command: "ADD_NETWORK".into(),
            reply: reply.trim_end().to_owned(),
        })?;
        let result = (|| {
            self.expect_ok(&format!("SET_NETWORK {id} ssid {}", hex_encode(&net.ssid)))?;
            match &net.key {
                NetworkKey::Open => self.expect_ok(&format!("SET_NETWORK {id} key_mgmt NONE"))?,
                NetworkKey::Passphrase(p) => {
                    self.expect_ok(&format!("SET_NETWORK {id} psk \"{p}\""))?;
                    if net.sae {
                        // only when built with SAE; WPA2 works without it
                        if let Err(e) = self
                            .expect_ok(&format!("SET_NETWORK {id} key_mgmt WPA-PSK SAE"))
                            .and_then(|()| {
                                self.expect_ok(&format!("SET_NETWORK {id} ieee80211w 1"))
                            })
                        {
                            log::info!("MiSTer: WPA3 not available, WPA2 only: {e}");
                            let _ = self.expect_ok(&format!("SET_NETWORK {id} key_mgmt WPA-PSK"));
                        }
                    }
                }
                NetworkKey::Psk(psk) => {
                    self.expect_ok(&format!("SET_NETWORK {id} psk {}", hex_encode(psk)))?
                }
            }
            if net.hidden {
                self.expect_ok(&format!("SET_NETWORK {id} scan_ssid 1"))?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = self.remove_network(id);
            return Err(e);
        }
        Ok(id)
    }

    /// `SELECT_NETWORK <id>`: connect to it; the daemon disables every
    /// other network until they are enabled again.
    fn select_network(&mut self, id: u32) -> Result<(), WpaError> {
        self.expect_ok(&format!("SELECT_NETWORK {id}"))
    }

    /// `ENABLE_NETWORK <id>`; with `connect` false, `no-connect` (only
    /// clears the disabled flag).
    fn enable_network(&mut self, id: u32, connect: bool) -> Result<(), WpaError> {
        if connect {
            self.expect_ok(&format!("ENABLE_NETWORK {id}"))
        } else {
            self.expect_ok(&format!("ENABLE_NETWORK {id} no-connect"))
        }
    }

    /// `REMOVE_NETWORK <id>`.
    fn remove_network(&mut self, id: u32) -> Result<(), WpaError> {
        self.expect_ok(&format!("REMOVE_NETWORK {id}"))
    }

    /// `DISCONNECT` (stays disconnected until `RECONNECT` or a select).
    fn disconnect(&mut self) -> Result<(), WpaError> {
        self.expect_ok("DISCONNECT")
    }

    /// `RECONNECT`.
    fn reconnect(&mut self) -> Result<(), WpaError> {
        self.expect_ok("RECONNECT")
    }

    /// `SET country <CC>`: the daemon sends the regulatory hint to the
    /// kernel itself (no `iw` needed); saved by `SAVE_CONFIG`.
    fn set_country(&mut self, code: &str) -> Result<(), WpaError> {
        let cc = normalize_country(code).ok_or(WpaError::Invalid("not a country code"))?;
        self.expect_ok(&format!("SET country {cc}"))
    }

    /// `GET country`.
    fn country(&mut self) -> Result<Option<String>, WpaError> {
        let reply = self.request("GET country")?;
        Ok(normalize_country(reply.trim_end()))
    }

    /// `SAVE_CONFIG`. A configuration without `update_config=1` refuses
    /// it: the option is then set (and saved with the rest).
    fn save_config(&mut self) -> Result<(), WpaError> {
        match self.expect_ok("SAVE_CONFIG") {
            Err(WpaError::Failed { .. }) => {
                self.expect_ok("SET update_config 1")?;
                self.expect_ok("SAVE_CONFIG")
            }
            r => r,
        }
    }

    /// `TERMINATE`: the daemon exits.
    fn terminate(&mut self) -> Result<(), WpaError> {
        self.expect_ok("TERMINATE")
    }
}

impl WpaRequest for WpaCtrl {
    fn request(&mut self, cmd: &str) -> Result<String, WpaError> {
        self.request_with(cmd, &mut poll_wait)
    }
}

/// A connection whose waits end when the worker is stopped.
struct Live<'a> {
    ctrl: &'a mut WpaCtrl,
    ctx: &'a WorkerContext<WifiState>,
}

impl WpaRequest for Live<'_> {
    fn request(&mut self, cmd: &str) -> Result<String, WpaError> {
        let ctx = self.ctx;
        self.ctrl.request_with(cmd, &mut |fd, ms| {
            Ok(match ctx.wait_timeout(&[Source::readable(fd)], ms)? {
                Ready::Stop => Wait::Stop,
                Ready::Timeout => Wait::Timeout,
                Ready::Sources(_) => Wait::Ready,
            })
        })
    }
}

// ---------------------------------------------------------------------------
// Daemon
// ---------------------------------------------------------------------------

/// The wireless interfaces (`/sys/class/net/<if>/wireless`), by name (udev
/// renames the first dongle `wlan0`).
pub fn wireless_interfaces(roots: &Roots) -> Vec<String> {
    let class = roots.sys.join("class/net");
    let mut out: Vec<String> = std::fs::read_dir(&class)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.path().join("wireless").is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The configuration text, when it exists.
pub fn read_config(roots: &Roots) -> Option<String> {
    std::fs::read_to_string(config_path(roots)).ok()
}

/// Connects to the daemon of `iface` (the socket named by the
/// configuration's `ctrl_interface`) and checks it answers `PING`.
pub fn connect(roots: &Roots, iface: &str) -> Result<WpaCtrl, WpaError> {
    let summary = read_config(roots)
        .or_else(|| std::fs::read_to_string(disabled_config_path(roots)).ok())
        .map(|t| parse_config(&t))
        .unwrap_or_default();
    connect_to(&ctrl_socket_path(roots, &summary, iface))
}

fn connect_to(path: &Path) -> Result<WpaCtrl, WpaError> {
    let mut ctrl = WpaCtrl::open(path).map_err(|_| WpaError::NotRunning)?;
    if ctrl.ping() {
        Ok(ctrl)
    } else {
        Err(WpaError::NotRunning)
    }
}

/// Makes sure wpa_supplicant runs on `iface` with a control socket and
/// returns a connection to it:
///
/// 1. no configuration: the one saved when Wi-Fi was turned off is put
///    back, else the first configuration is written
///    ([`first_time_config`], with `country`);
/// 2. a configuration without `ctrl_interface` gets
///    `ctrl_interface=/run/wpa_supplicant` (a daemon already running on it
///    has no socket and is restarted);
/// 3. when the socket does not answer, a daemon left on the interface
///    (its pid file) is stopped and `/usr/sbin/wpa_supplicant` is exec'ed
///    with the arguments of `/etc/network/interfaces`; it forks once its
///    socket exists.
///
/// Blocking (the daemon's start, about 100 ms, estimate): call it on a
/// worker.
pub fn start(
    roots: &Roots,
    ops: &dyn SystemOps,
    iface: &str,
    country: Option<&str>,
) -> Result<WpaCtrl, WpaError> {
    if !valid_interface(iface) {
        return Err(WpaError::Invalid("not an interface name"));
    }
    let path = config_path(roots);
    let text = match read_config(roots) {
        Some(t) => t,
        None => {
            let disabled = disabled_config_path(roots);
            if disabled.is_file() {
                std::fs::rename(&disabled, &path)?;
                log::info!("MiSTer: Wi-Fi configuration restored");
            } else {
                let country = country.and_then(normalize_country);
                write_atomic(
                    &path,
                    first_time_config(country.as_deref()).as_bytes(),
                    None,
                )?;
                log::info!("MiSTer: first Wi-Fi configuration written");
            }
            std::fs::read_to_string(&path)?
        }
    };
    let mut summary = parse_config(&text);
    let mut restart = false;
    if summary.ctrl_interface.is_none() {
        write_atomic(
            &path,
            set_global(&text, "ctrl_interface", DEFAULT_CTRL_DIR).as_bytes(),
            None,
        )?;
        summary.ctrl_interface = Some(DEFAULT_CTRL_DIR.into());
        restart = true;
        log::info!("MiSTer: ctrl_interface added to the Wi-Fi configuration");
    }
    let socket = ctrl_socket_path(roots, &summary, iface);
    if !restart && let Ok(ctrl) = connect_to(&socket) {
        return Ok(ctrl);
    }
    let pid_file = pid_file(iface);
    if let Some(pid) = daemon_pid(roots, &pid_file, "wpa_supplicant") {
        log::info!("MiSTer: stopping wpa_supplicant (pid {pid}) without control socket");
        if !ops.terminate(pid, TERMINATE_TIMEOUT_MS)? {
            log::warn!("MiSTer: wpa_supplicant (pid {pid}) did not exit");
        }
    }
    let program = roots.map(WPA_SUPPLICANT);
    let args = daemon_args(iface, &path, &roots.map(&pid_file));
    log::info!("MiSTer: starting {} on {iface}", program.display());
    let status = ops.run(&program, &args)?;
    if !status.success() {
        // also when ifup started one at the same time: try its socket
        log::warn!("MiSTer: wpa_supplicant exited with {status}");
    }
    connect_to(&socket)
}

/// Turns Wi-Fi off: `TERMINATE` (when a connection is given) and the
/// configuration renamed to [`CONFIG_DISABLED`], so `ifup` does not start
/// the daemon at the next boot. [`start`] renames it back.
pub fn disable(roots: &Roots, ctrl: Option<&mut dyn WpaRequest>) -> Result<(), WpaError> {
    if let Some(ctrl) = ctrl
        && let Err(e) = ctrl.terminate()
    {
        log::warn!("MiSTer: wpa_supplicant TERMINATE failed: {e}");
    }
    let path = config_path(roots);
    if path.is_file() {
        std::fs::rename(&path, disabled_config_path(roots))?;
        log::info!("MiSTer: Wi-Fi turned off");
    }
    Ok(())
}

/// Sets the country in the configuration file itself (Wi-Fi off; the
/// daemon would overwrite the file on its next save otherwise). The
/// active or the turned-off configuration is edited; `false` when there
/// is none.
pub fn set_country_in_file(roots: &Roots, code: &str) -> Result<bool, WpaError> {
    let cc = normalize_country(code).ok_or(WpaError::Invalid("not a country code"))?;
    for path in [config_path(roots), disabled_config_path(roots)] {
        // re-read just before writing (wifi.sh may have changed it)
        if let Ok(text) = std::fs::read_to_string(&path) {
            write_atomic(&path, set_global(&text, "country", &cc).as_bytes(), None)?;
            return Ok(true);
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// The Wi-Fi menu's worker
// ---------------------------------------------------------------------------

/// What the Wi-Fi menu asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WifiCommand {
    /// Re-read status, signal, networks and country.
    Refresh,
    /// Start a scan; the results come with [`WifiState::scan`].
    Scan,
    /// Turn Wi-Fi on (see [`start`]); `country` for a first configuration.
    Enable {
        country: Option<String>,
    },
    /// Turn Wi-Fi off (see [`disable`]).
    Disable,
    /// Add a network and connect to it. Networks with the same SSID are
    /// replaced once it connects; it is removed again if its key is wrong.
    Add(NewNetwork),
    /// Connect to a configured network.
    Connect(u32),
    /// Remove a configured network.
    Forget(u32),
    /// Set the regulatory country.
    SetCountry(String),
    Disconnect,
    Reconnect,
}

/// A one-time message for the menu (a popup), numbered so a menu shows
/// each once even when it misses a state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub seq: u64,
    pub kind: NoticeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeKind {
    Connected {
        ssid: Vec<u8>,
    },
    WrongKey {
        ssid: Vec<u8>,
    },
    /// The selected network is not in range (yet).
    NotFound {
        ssid: Vec<u8>,
    },
    AssocRejected,
    ScanFailed,
    NoInterface,
    /// A command failed; `error` is [`WpaError`]'s text.
    Failed {
        action: &'static str,
        error: String,
    },
}

/// The Wi-Fi as the menu shows it, posted after each change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WifiState {
    /// The wireless interface; `None`: no adapter.
    pub interface: Option<String>,
    /// The configuration exists: Wi-Fi starts at boot.
    pub enabled: bool,
    /// The daemon answers on its control socket.
    pub running: bool,
    pub status: Option<Status>,
    pub signal: Option<Signal>,
    pub networks: Vec<NetworkEntry>,
    /// The last scan's results, as received.
    pub scan: Vec<ScanResult>,
    pub scanning: bool,
    pub country: Option<String>,
    /// The last [`MAX_NOTICES`] notices, oldest first.
    pub notices: Vec<Notice>,
}

impl WifiState {
    /// Notices newer than `seq`.
    pub fn notices_after(&self, seq: u64) -> impl Iterator<Item = &Notice> {
        self.notices.iter().filter(move |n| n.seq > seq)
    }
}

/// The menu's commands, handed to the worker through an `eventfd`.
struct CommandQueue {
    fd: EventFd,
    queue: Mutex<VecDeque<WifiCommand>>,
}

impl CommandQueue {
    fn new() -> io::Result<Self> {
        Ok(Self {
            fd: EventFd::new()?,
            queue: Mutex::new(VecDeque::new()),
        })
    }

    fn push(&self, cmd: WifiCommand) {
        {
            let mut q = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            if q.len() == MAX_QUEUED_COMMANDS {
                log::warn!("MiSTer: Wi-Fi command dropped, queue full");
                return;
            }
            q.push_back(cmd);
        }
        self.fd.signal();
    }

    fn take(&self) -> VecDeque<WifiCommand> {
        // resets the eventfd
        let _ = self.fd.take();
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// A connection being made by `SELECT_NETWORK`.
struct Pending {
    id: u32,
    ssid: Vec<u8>,
    /// Enabled before the select (re-enabled with `no-connect` after).
    reenable: Vec<u32>,
    /// Networks with the same SSID that the new one replaces.
    replaces: Vec<u32>,
    /// Added by this menu: saved on success, removed on a wrong key.
    added: bool,
    not_found_reported: bool,
}

/// The worker's side of the Wi-Fi menu.
struct Session {
    roots: Roots,
    ops: Arc<dyn SystemOps>,
    ctrl: Option<WpaCtrl>,
    state: WifiState,
    pending: Option<Pending>,
    /// A change not saved yet.
    dirty: bool,
    /// The country chosen while Wi-Fi was off without configuration.
    country: Option<String>,
    seq: u64,
    /// Set once the worker is stopping: requests use plain waits.
    stopping: bool,
}

impl Session {
    fn new(roots: Roots, ops: Arc<dyn SystemOps>) -> Self {
        Self {
            roots,
            ops,
            ctrl: None,
            state: WifiState::default(),
            pending: None,
            dirty: false,
            country: None,
            seq: 0,
            stopping: false,
        }
    }

    fn notice(&mut self, kind: NoticeKind) {
        self.seq += 1;
        if self.state.notices.len() == MAX_NOTICES {
            self.state.notices.remove(0);
        }
        self.state.notices.push(Notice {
            seq: self.seq,
            kind,
        });
    }

    fn failed(&mut self, action: &'static str, e: &WpaError) {
        log::warn!("MiSTer: Wi-Fi {action} failed: {e}");
        self.notice(NoticeKind::Failed {
            action,
            error: e.to_string(),
        });
    }

    /// Runs `f` on the connection; a lost connection is dropped.
    fn req<R>(
        &mut self,
        ctx: &WorkerContext<WifiState>,
        f: impl FnOnce(&mut dyn WpaRequest) -> Result<R, WpaError>,
    ) -> Result<R, WpaError> {
        if !self.stopping && ctx.stopped() {
            // from now on, requests wait without the worker's stop
            self.stopping = true;
        }
        let Some(ctrl) = self.ctrl.as_mut() else {
            return Err(WpaError::NotRunning);
        };
        let r = if self.stopping {
            ctrl.set_timeout(CLEANUP_TIMEOUT_MS);
            f(ctrl as &mut dyn WpaRequest)
        } else {
            f(&mut Live { ctrl, ctx })
        };
        if let Err(e) = &r
            && e.is_disconnect()
        {
            log::warn!("MiSTer: connection to wpa_supplicant lost: {e}");
            self.lost();
        }
        r
    }

    fn lost(&mut self) {
        self.ctrl = None;
        self.pending = None;
        self.state.running = false;
        self.state.status = None;
        self.state.signal = None;
        self.state.scanning = false;
    }

    /// Re-reads the interface and the configuration, and connects to a
    /// daemon that started meanwhile (`ifup` on a hot-plugged dongle).
    fn probe(&mut self, ctx: &WorkerContext<WifiState>) {
        self.state.interface = wireless_interfaces(&self.roots).into_iter().next();
        let conf = read_config(&self.roots);
        self.state.enabled = conf.is_some();
        if self.ctrl.is_none()
            && let Some(iface) = self.state.interface.clone()
            && let Ok(mut ctrl) = connect(&self.roots, &iface)
        {
            match ctrl.attach() {
                Ok(()) => {
                    self.ctrl = Some(ctrl);
                    self.state.running = true;
                    self.refresh(ctx);
                    self.load_country(ctx);
                }
                Err(e) => log::warn!("MiSTer: wpa_supplicant ATTACH failed: {e}"),
            }
        }
        if self.ctrl.is_none() {
            self.state.running = false;
            self.state.country = conf
                .as_deref()
                .and_then(|t| parse_config(t).country)
                .or_else(|| self.country.clone());
        }
    }

    fn refresh(&mut self, ctx: &WorkerContext<WifiState>) {
        let r = self.req(ctx, |c| {
            let status = c.status()?;
            let signal = if status.is_connected() {
                c.signal_poll()?
            } else {
                None
            };
            Ok((status, signal, c.list_networks()?))
        });
        if let Ok((status, signal, networks)) = r {
            self.state.status = Some(status);
            self.state.signal = signal;
            self.state.networks = networks;
        }
    }

    /// The country once connected: the daemon's (`GET country`), else the
    /// file's, else the one chosen while Wi-Fi was off. Afterwards it
    /// follows `SET country` and `CTRL-EVENT-REGDOM-CHANGE`.
    fn load_country(&mut self, ctx: &WorkerContext<WifiState>) {
        let daemon = self.req(ctx, |c| c.country()).ok().flatten();
        self.state.country = daemon
            .or_else(|| read_config(&self.roots).and_then(|t| parse_config(&t).country))
            .or_else(|| self.country.clone());
    }

    fn command(&mut self, ctx: &WorkerContext<WifiState>, cmd: WifiCommand) {
        match cmd {
            WifiCommand::Refresh => {
                self.probe(ctx);
                self.refresh(ctx);
            }
            WifiCommand::Scan => match self.req(ctx, |c| c.scan()) {
                Ok(_) => self.state.scanning = true,
                Err(e) => self.failed("scan", &e),
            },
            WifiCommand::Enable { country } => self.enable(ctx, country),
            WifiCommand::Disable => self.disable(ctx),
            WifiCommand::Add(net) => self.add(ctx, net),
            WifiCommand::Connect(id) => {
                let ssid = self
                    .state
                    .networks
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| n.ssid.clone())
                    .unwrap_or_default();
                if let Err(e) = self.begin_select(ctx, id, ssid, false, Vec::new()) {
                    self.failed("connect", &e);
                }
            }
            WifiCommand::Forget(id) => self.forget(ctx, id),
            WifiCommand::SetCountry(code) => self.set_country(ctx, &code),
            WifiCommand::Disconnect => {
                if let Err(e) = self.req(ctx, |c| c.disconnect()) {
                    self.failed("disconnect", &e);
                }
            }
            WifiCommand::Reconnect => {
                if let Err(e) = self.req(ctx, |c| c.reconnect()) {
                    self.failed("reconnect", &e);
                }
            }
        }
    }

    fn enable(&mut self, ctx: &WorkerContext<WifiState>, country: Option<String>) {
        self.probe(ctx);
        let Some(iface) = self.state.interface.clone() else {
            self.notice(NoticeKind::NoInterface);
            return;
        };
        if self.ctrl.is_none() || !self.state.enabled {
            let country = country.or_else(|| self.country.clone());
            match start(&self.roots, self.ops.as_ref(), &iface, country.as_deref()) {
                Ok(mut ctrl) => {
                    if let Err(e) = ctrl.attach() {
                        self.failed("enable", &e);
                        return;
                    }
                    self.ctrl = Some(ctrl);
                    self.state.running = true;
                }
                Err(e) => {
                    self.failed("enable", &e);
                    return;
                }
            }
        }
        self.state.enabled = true;
        self.refresh(ctx);
        self.load_country(ctx);
    }

    fn disable(&mut self, ctx: &WorkerContext<WifiState>) {
        if self.ctrl.is_some() {
            self.finish_pending(ctx, false);
            self.save_if_dirty(ctx);
        }
        let r = match self.ctrl.as_mut() {
            Some(ctrl) => disable(&self.roots, Some(ctrl as &mut dyn WpaRequest)),
            None => disable(&self.roots, None),
        };
        self.lost();
        self.state.networks.clear();
        self.state.scan.clear();
        self.state.enabled = read_config(&self.roots).is_some();
        if let Err(e) = r {
            self.failed("disable", &e);
        }
    }

    fn add(&mut self, ctx: &WorkerContext<WifiState>, net: NewNetwork) {
        if let Err(e) = net.validate() {
            self.failed("add", &e);
            return;
        }
        let r = self.req(ctx, |c| {
            let replaces: Vec<u32> = c
                .list_networks()?
                .iter()
                .filter(|n| n.ssid == net.ssid)
                .map(|n| n.id)
                .collect();
            Ok((c.add_network(&net)?, replaces))
        });
        match r {
            Ok((id, replaces)) => {
                if let Err(e) = self.begin_select(ctx, id, net.ssid, true, replaces) {
                    self.failed("connect", &e);
                }
            }
            Err(e) => self.failed("add", &e),
        }
    }

    /// `SELECT_NETWORK`, remembering what to restore once it is decided.
    fn begin_select(
        &mut self,
        ctx: &WorkerContext<WifiState>,
        id: u32,
        ssid: Vec<u8>,
        added: bool,
        replaces: Vec<u32>,
    ) -> Result<(), WpaError> {
        // a previous attempt is left as if the menu had closed
        self.finish_pending(ctx, false);
        let networks = self.req(ctx, |c| c.list_networks())?;
        let reenable = networks
            .iter()
            .filter(|n| !n.disabled && n.id != id)
            .map(|n| n.id)
            .collect();
        self.pending = Some(Pending {
            id,
            ssid,
            reenable,
            replaces,
            added,
            not_found_reported: false,
        });
        match self.req(ctx, |c| c.select_network(id)) {
            // sent: decided when the menu closes
            Ok(()) | Err(WpaError::Stopped) => Ok(()),
            Err(e) => {
                self.finish_pending(ctx, true);
                Err(e)
            }
        }
    }

    /// Ends a connection attempt: `connected` (or abandoned with an added
    /// network) keeps the new network and removes those it replaces; a
    /// failed added network is removed. The networks enabled before are
    /// enabled again (without connecting), then the configuration is saved
    /// if anything persistent changed.
    fn finish_pending(&mut self, ctx: &WorkerContext<WifiState>, failed: bool) {
        let Some(p) = self.pending.take() else {
            return;
        };
        let kept = !(p.added && failed);
        let _ = self.req(ctx, |c| {
            // each step even when one fails (a network removed meanwhile)
            let mut first_error = Ok(());
            let mut step = |r: Result<(), WpaError>| {
                if let Err(e) = r {
                    log::warn!("MiSTer: Wi-Fi network update failed: {e}");
                    let lost = e.is_disconnect() || matches!(e, WpaError::Stopped);
                    if first_error.is_ok() {
                        first_error = Err(e);
                    }
                    return !lost;
                }
                true
            };
            let removed: &[u32] = if kept { &p.replaces } else { &[] };
            if !kept && !step(c.remove_network(p.id)) {
                return first_error;
            }
            for &old in removed {
                if !step(c.remove_network(old)) {
                    return first_error;
                }
            }
            for &id in p.reenable.iter().filter(|id| !removed.contains(id)) {
                if !step(c.enable_network(id, false)) {
                    return first_error;
                }
            }
            first_error
        });
        if p.added && !failed {
            self.dirty = true;
        }
        self.save_if_dirty(ctx);
    }

    fn save_if_dirty(&mut self, ctx: &WorkerContext<WifiState>) {
        if !self.dirty || self.pending.is_some() {
            return;
        }
        match self.req(ctx, |c| c.save_config()) {
            Ok(()) => self.dirty = false,
            Err(e) => self.failed("save", &e),
        }
    }

    fn forget(&mut self, ctx: &WorkerContext<WifiState>, id: u32) {
        if let Some(p) = self.pending.as_mut() {
            p.reenable.retain(|&n| n != id);
            p.replaces.retain(|&n| n != id);
            if p.id == id {
                // nothing left to decide
                p.added = false;
                p.replaces.clear();
                self.finish_pending(ctx, false);
            }
        }
        match self.req(ctx, |c| c.remove_network(id)) {
            Ok(()) => {
                self.dirty = true;
                self.save_if_dirty(ctx);
            }
            Err(e) => self.failed("forget", &e),
        }
    }

    fn set_country(&mut self, ctx: &WorkerContext<WifiState>, code: &str) {
        let Some(cc) = normalize_country(code) else {
            self.failed("country", &WpaError::Invalid("not a country code"));
            return;
        };
        if self.ctrl.is_some() {
            match self.req(ctx, |c| c.set_country(&cc)) {
                Ok(()) => {
                    self.dirty = true;
                    self.save_if_dirty(ctx);
                    self.state.country = Some(cc);
                }
                Err(e) => self.failed("country", &e),
            }
            return;
        }
        match set_country_in_file(&self.roots, &cc) {
            Ok(_) => {
                self.country = Some(cc.clone());
                self.state.country = Some(cc);
            }
            Err(e) => self.failed("country", &e),
        }
    }

    /// Handles a burst of events, then refreshes once.
    fn events(&mut self, ctx: &WorkerContext<WifiState>, msgs: &[String]) {
        let mut refresh = false;
        for msg in msgs {
            let Some((_, event)) = parse_event(msg) else {
                continue;
            };
            let wrong_key = event.is_wrong_key();
            match event {
                WpaEvent::ScanStarted => self.state.scanning = true,
                WpaEvent::ScanResults => {
                    self.state.scanning = false;
                    if let Ok(scan) = self.req(ctx, |c| c.scan_results()) {
                        self.state.scan = scan;
                    }
                }
                WpaEvent::ScanFailed => {
                    self.state.scanning = false;
                    self.notice(NoticeKind::ScanFailed);
                }
                WpaEvent::Connected { id, .. } => {
                    if let Some(p) = &self.pending
                        && id.is_none_or(|id| id == p.id)
                    {
                        let ssid = p.ssid.clone();
                        self.finish_pending(ctx, false);
                        self.notice(NoticeKind::Connected { ssid });
                    }
                    refresh = true;
                }
                WpaEvent::TempDisabled { id, ssid, .. } if wrong_key => {
                    if self.pending.as_ref().is_some_and(|p| p.id == id) {
                        self.finish_pending(ctx, true);
                    }
                    self.notice(NoticeKind::WrongKey { ssid });
                    refresh = true;
                }
                WpaEvent::NetworkNotFound => {
                    if let Some(p) = self.pending.as_mut()
                        && !p.not_found_reported
                    {
                        p.not_found_reported = true;
                        let ssid = p.ssid.clone();
                        self.notice(NoticeKind::NotFound { ssid });
                    }
                }
                WpaEvent::AssocReject { .. } => {
                    self.notice(NoticeKind::AssocRejected);
                    refresh = true;
                }
                WpaEvent::Terminating => {
                    self.lost();
                    return;
                }
                WpaEvent::RegdomChange { alpha2 } => {
                    if let Some(cc) = alpha2.as_deref().and_then(normalize_country) {
                        self.state.country = Some(cc);
                    }
                }
                WpaEvent::Other(text) => {
                    // BSS-ADDED/REMOVED come by the dozen with each scan
                    if !text.starts_with("CTRL-EVENT-BSS-") {
                        refresh = true;
                    }
                }
                WpaEvent::Disconnected { .. } | WpaEvent::TempDisabled { .. } => refresh = true,
            }
        }
        if refresh && self.ctrl.is_some() {
            self.refresh(ctx);
        }
    }

    /// The menu is closing: an attempt still pending is decided as if it
    /// had worked (an added network is kept), unsaved changes are saved,
    /// and the connection is detached. Bounded by the cleanup timeout.
    fn close(&mut self, ctx: &WorkerContext<WifiState>) {
        self.stopping = true;
        if self.ctrl.is_some() {
            self.finish_pending(ctx, false);
            self.save_if_dirty(ctx);
            let _ = self.req(ctx, |c| c.expect_ok("DETACH"));
        }
    }
}

/// The network status a [`WifiMonitor`] keeps for NETWORK SETTINGS (latest
/// value wins, taken by [`WifiMonitor::take_net`]).
type NetSlot = Mutex<Option<NetStatus>>;

/// Puts a new network status in `slot`; the worker's next post wakes the
/// menu.
fn set_net(slot: &NetSlot, roots: &Roots) {
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(net::snapshot(roots));
}

/// The body of the Wi-Fi worker.
fn run_session(
    ctx: &WorkerContext<WifiState>,
    session: &mut Session,
    queue: &CommandQueue,
    mut netlink: Option<NetlinkSocket>,
    net: &NetSlot,
) {
    // the netlink socket is subscribed before this first snapshot, so no
    // change is missed
    set_net(net, &session.roots);
    session.probe(ctx);
    ctx.post(session.state.clone());
    let mut msgs = Vec::new();
    let mut net_events = Vec::new();
    loop {
        // events already queued during the last requests come first
        let queued = session.ctrl.as_ref().is_some_and(WpaCtrl::has_events);
        let (ready, ctrl_ready, net_ready) = if queued {
            (true, true, false)
        } else {
            let mut sources = [Source::readable(queue.fd.as_fd()); 3];
            let mut n = 1;
            let mut ctrl_index = None;
            let mut net_index = None;
            if let Some(ctrl) = &session.ctrl {
                sources[n] = Source::readable(ctrl.as_fd());
                ctrl_index = Some(n);
                n += 1;
            }
            if let Some(nl) = &netlink {
                sources[n] = Source::readable(nl.as_fd());
                net_index = Some(n);
                n += 1;
            }
            match ctx.wait(&sources[..n]) {
                Ok(Ready::Stop) => break,
                Ok(r) => (
                    r.is_ready(0),
                    ctrl_index.is_some_and(|i| r.is_ready(i)),
                    net_index.is_some_and(|i| r.is_ready(i)),
                ),
                Err(e) => {
                    log::error!("MiSTer: Wi-Fi worker stopped: {e}");
                    break;
                }
            }
        };
        if ctrl_ready && let Some(ctrl) = session.ctrl.as_mut() {
            msgs.clear();
            if let Err(e) = ctrl.read_events(&mut msgs) {
                log::warn!("MiSTer: wpa_supplicant connection lost: {e}");
                session.lost();
            }
            session.events(ctx, &msgs);
        }
        if ready {
            let commands = queue.take();
            let any = !commands.is_empty();
            for cmd in commands {
                session.command(ctx, cmd);
                if ctx.stopped() {
                    break;
                }
            }
            if any && session.ctrl.is_some() && !ctx.stopped() {
                session.refresh(ctx);
            }
        }
        if net_ready && let Some(nl) = netlink.as_mut() {
            net_events.clear();
            match nl.read_events(&mut net_events) {
                Ok(()) => {
                    if !net_events.is_empty() {
                        // a link, an address or a route changed: the
                        // status of NETWORK SETTINGS
                        set_net(net, &session.roots);
                        // a dongle plugged in, a DHCP address on wlan0...
                        session.probe(ctx);
                        session.refresh(ctx);
                    }
                }
                Err(e) => {
                    log::warn!("MiSTer: netlink read failed: {e}");
                    netlink = None;
                }
            }
        }
        if ctx.stopped() {
            break;
        }
        ctx.post(session.state.clone());
    }
    session.close(ctx);
}

/// The Wi-Fi menu's handle: commands in, [`WifiState`]s and the network
/// status out. Dropping it stops the worker (an attempt still pending is
/// kept and saved first) without waiting: see [`wait_closed`].
///
/// NETWORK SETTINGS's status (addresses, links, gateway) comes from the
/// same worker: it already sleeps on an rtnetlink socket for the Wi-Fi
/// rows, so one thread and one netlink socket serve the whole screen.
pub struct WifiMonitor {
    worker: Worker<WifiState>,
    queue: Arc<CommandQueue>,
    net: Arc<NetSlot>,
}

/// The workers of closed Wi-Fi menus still saving and detaching, and how
/// many of them a [`wait_closed`] is joining right now.
struct Closing {
    threads: Vec<std::thread::JoinHandle<()>>,
    joining: usize,
}

static CLOSING: Mutex<Closing> = Mutex::new(Closing {
    threads: Vec::new(),
    joining: 0,
});

/// Signalled when a [`wait_closed`] has joined the workers it took.
static CLOSED: std::sync::Condvar = std::sync::Condvar::new();

/// Waits until the workers of closed Wi-Fi menus have saved the daemon's
/// configuration and detached from it (at most the cleanup timeout per
/// request when the daemon hangs; at once otherwise). Called before a new
/// Wi-Fi worker starts, so two sessions never talk to the daemon at the
/// same time, and before a reboot or power-off.
///
/// Several threads may wait at once (a reboot from a worker while the menu
/// thread opens another Wi-Fi menu): each returns only once every closing
/// worker has ended, including the ones another waiter is joining.
pub fn wait_closed() {
    let mut closing = CLOSING.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if !closing.threads.is_empty() {
            let threads = std::mem::take(&mut closing.threads);
            let n = threads.len();
            closing.joining += n;
            drop(closing);
            for thread in threads {
                if thread.join().is_err() {
                    log::error!("MiSTer system worker panicked");
                }
            }
            closing = CLOSING.lock().unwrap_or_else(PoisonError::into_inner);
            closing.joining -= n;
            CLOSED.notify_all();
            continue;
        }
        if closing.joining == 0 {
            return;
        }
        closing = CLOSED.wait(closing).unwrap_or_else(PoisonError::into_inner);
    }
}

impl WifiMonitor {
    /// Starts the worker, once the worker of a menu closed just before has
    /// finished ([`wait_closed`]). It connects to a running daemon (it
    /// never starts one by itself: [`WifiCommand::Enable`] does) and posts
    /// a first state. `waker` is called after each post.
    pub fn start(roots: Roots, ops: Arc<dyn SystemOps>, waker: Option<Waker>) -> io::Result<Self> {
        wait_closed();
        let queue = Arc::new(CommandQueue::new()?);
        let netlink = NetlinkSocket::open()
            .map_err(|e| log::warn!("MiSTer: no netlink events for the Wi-Fi menu: {e}"))
            .ok();
        let worker_queue = Arc::clone(&queue);
        let net = Arc::new(NetSlot::new(None));
        let worker_net = Arc::clone(&net);
        let worker = Worker::spawn("wifi", waker, move |ctx| {
            let mut session = Session::new(roots, ops);
            run_session(ctx, &mut session, &worker_queue, netlink, &worker_net);
        })?;
        Ok(Self { worker, queue, net })
    }

    /// Queues a command for the worker.
    pub fn send(&self, cmd: WifiCommand) {
        self.queue.push(cmd);
    }

    /// The latest state posted since the last call.
    pub fn take(&self) -> Option<WifiState> {
        self.worker.take()
    }

    /// The latest network status since the last call: a first one when
    /// the worker starts, then one after each burst of rtnetlink events
    /// (link, IPv4 address or route changes).
    pub fn take_net(&self) -> Option<NetStatus> {
        self.net
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl Drop for WifiMonitor {
    /// Closing NETWORK SETTINGS: the worker saves and detaches on its own
    /// thread (bounded requests, up to the cleanup timeout each when the
    /// daemon hangs) instead of blocking the UI thread; [`wait_closed`]
    /// waits for it. Everything it uses is its own (the session, its
    /// sockets, the queue's `Arc`); its last posts reach no menu.
    fn drop(&mut self) {
        if let Some(thread) = self.worker.stop_detached() {
            let mut closing = CLOSING.lock().unwrap_or_else(PoisonError::into_inner);
            closing.threads.retain(|t| !t.is_finished());
            closing.threads.push(thread);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::netconfig::tests::FakeOps;
    use super::*;
    use std::fs;
    use std::thread::JoinHandle;

    fn fixture(name: &str) -> String {
        crate::test_support::fixture_string(&format!("mister-system/{name}"))
    }

    // ---- encodings and parsers ----

    #[test]
    fn printf_encoding_round_trips() {
        let raw = b"caf\xc3\xa9 \"x\"\\\t\n\r\x1b\x01~".to_vec();
        let enc = printf_encode(&raw);
        assert_eq!(enc, "caf\\xc3\\xa9 \\\"x\\\"\\\\\\t\\n\\r\\e\\x01~");
        assert_eq!(printf_decode(&enc), raw);
        // one hex digit, octal, unknown escape, trailing backslash
        assert_eq!(printf_decode("\\x4g"), b"\x04g");
        assert_eq!(printf_decode("\\101\\0z"), b"A\0z");
        assert_eq!(printf_decode("a\\qb"), b"aqb");
        assert_eq!(printf_decode("a\\"), b"a");
        assert_eq!(hex_encode(b"Ab\xff"), "4162ff");
    }

    #[test]
    fn scan_results_are_parsed() {
        let r = parse_scan_results(&fixture("wpa-scan-results.txt"));
        assert_eq!(r.len(), 7);
        assert_eq!(r[0].bssid, "a0:b1:c2:d3:e4:f5");
        assert_eq!(r[0].frequency, 5180);
        assert_eq!(r[0].signal, -48);
        assert_eq!(r[0].ssid, b"Home");
        assert_eq!(r[0].security(), Security::Psk { sae: true });
        assert_eq!(r[2].ssid, "Café \"Wi-Fi\"".as_bytes());
        assert_eq!(r[2].security(), Security::Open);
        assert!(r[3].is_hidden());
        assert_eq!(r[4].security(), Security::Enterprise);
        assert_eq!(r[5].security(), Security::Sae);
        assert_eq!(r[6].security(), Security::Wep);
        let best = strongest_per_ssid(&r);
        assert_eq!(
            best.iter().map(ScanResult::ssid_text).collect::<Vec<_>>(),
            ["Home", "Café \"Wi-Fi\"", "Office", "WPA3 only", "Old"]
        );
        assert!(
            parse_scan_results("bssid / frequency / signal level / flags / ssid\nbad line\n")
                .is_empty()
        );
        assert!(parse_scan_results("").is_empty());
    }

    #[test]
    fn security_flags() {
        assert_eq!(
            classify_flags("[WPA2-PSK-CCMP][ESS]"),
            Security::Psk { sae: false }
        );
        assert_eq!(
            classify_flags("[WPA-PSK-TKIP][WPA2-PSK-CCMP+TKIP][WPS][ESS]"),
            Security::Psk { sae: false }
        );
        assert_eq!(classify_flags("[RSN-SAE-CCMP][ESS]"), Security::Sae);
        assert_eq!(
            classify_flags("[WPA2-EAP+FT/EAP-CCMP][ESS]"),
            Security::Enterprise
        );
        assert_eq!(classify_flags("[WPA2-OWE-CCMP][ESS]"), Security::Owe);
        assert_eq!(classify_flags("[WEP][ESS]"), Security::Wep);
        assert_eq!(classify_flags("[ESS]"), Security::Open);
        assert_eq!(classify_flags(""), Security::Open);
        assert!(Security::Sae.is_supported() && !Security::Wep.is_supported());
        assert_eq!(signal_quality(-50), 100);
        assert_eq!(signal_quality(-75), 50);
        assert_eq!(signal_quality(-110), 0);
        assert_eq!(signal_quality(70), 70);
    }

    #[test]
    fn networks_status_and_signal() {
        let n = parse_list_networks(&fixture("wpa-list-networks.txt"));
        assert_eq!(n.len(), 3);
        assert!(n[0].current && !n[0].disabled);
        assert_eq!(n[0].ssid_text(), "Home");
        assert!(n[1].disabled && !n[1].current);
        assert_eq!(n[2].ssid, b"tab\there");
        assert!(n[2].temp_disabled);

        let s = parse_status(&fixture("wpa-status.txt"));
        assert!(s.is_connected());
        assert_eq!(s.ssid.as_deref(), Some(&b"Home"[..]));
        assert_eq!(s.id, Some(0));
        assert_eq!(s.frequency, Some(5180));
        assert_eq!(s.key_mgmt.as_deref(), Some("WPA2-PSK"));
        assert_eq!(s.ip_address, Some(Ipv4Addr::new(192, 168, 1, 42)));
        assert_eq!(s.address.as_deref(), Some("00:e0:4c:12:34:56"));
        let idle = parse_status("wpa_state=SCANNING\naddress=00:e0:4c:12:34:56\n");
        assert_eq!(idle.wpa_state, WpaState::Scanning);
        assert!(!idle.is_connected() && !idle.wpa_state.is_connecting());
        assert!(WpaState::parse("4WAY_HANDSHAKE").is_connecting());
        assert_eq!(WpaState::parse("WEIRD"), WpaState::Other("WEIRD".into()));

        let sig = parse_signal_poll(&fixture("wpa-signal-poll.txt")).unwrap();
        assert_eq!(sig.rssi, Some(-48));
        assert_eq!(sig.link_speed, Some(433));
        assert_eq!(sig.noise, None);
        assert_eq!(sig.frequency, Some(5180));
        assert_eq!(parse_signal_poll("FAIL\n"), None);
    }

    #[test]
    fn events_are_parsed() {
        let ev = |s: &str| parse_event(s).unwrap().1;
        assert_eq!(
            parse_event("<3>CTRL-EVENT-SCAN-RESULTS ").unwrap(),
            (3, WpaEvent::ScanResults)
        );
        assert_eq!(ev("<3>CTRL-EVENT-SCAN-STARTED "), WpaEvent::ScanStarted);
        assert_eq!(
            ev("<3>CTRL-EVENT-SCAN-FAILED ret=-16"),
            WpaEvent::ScanFailed
        );
        assert_eq!(
            ev(
                "<3>CTRL-EVENT-CONNECTED - Connection to a0:b1:c2:d3:e4:f5 completed [id=2 id_str=]"
            ),
            WpaEvent::Connected {
                bssid: "a0:b1:c2:d3:e4:f5".into(),
                id: Some(2)
            }
        );
        assert_eq!(
            ev("<3>CTRL-EVENT-DISCONNECTED bssid=a0:b1:c2:d3:e4:f5 reason=3 locally_generated=1"),
            WpaEvent::Disconnected {
                bssid: "a0:b1:c2:d3:e4:f5".into(),
                reason: Some(3),
                locally_generated: true
            }
        );
        let wrong = ev(
            "<3>CTRL-EVENT-SSID-TEMP-DISABLED id=1 ssid=\"my \\\"net\\\" reason=X\" auth_failures=2 duration=20 reason=WRONG_KEY",
        );
        assert_eq!(
            wrong,
            WpaEvent::TempDisabled {
                id: 1,
                ssid: b"my \"net\" reason=X".to_vec(),
                reason: "WRONG_KEY".into(),
                auth_failures: 2
            }
        );
        assert!(wrong.is_wrong_key());
        assert_eq!(
            ev("<3>CTRL-EVENT-NETWORK-NOT-FOUND "),
            WpaEvent::NetworkNotFound
        );
        assert_eq!(
            ev("<3>CTRL-EVENT-REGDOM-CHANGE init=USER type=COUNTRY alpha2=FR"),
            WpaEvent::RegdomChange {
                alpha2: Some("FR".into())
            }
        );
        assert_eq!(ev("<3>CTRL-EVENT-TERMINATING "), WpaEvent::Terminating);
        assert_eq!(
            ev("<4>WPA: 4-Way Handshake failed - pre-shared key may be incorrect"),
            WpaEvent::Other("WPA: 4-Way Handshake failed - pre-shared key may be incorrect".into())
        );
        assert_eq!(parse_event("OK\n"), None);
        assert_eq!(parse_event("<x>Y"), None);
        assert_eq!(parse_event("<3"), None);
    }

    #[test]
    fn configurations_are_read_like_the_daemon() {
        let template = parse_config(&fixture("_wpa_supplicant.conf"));
        assert_eq!(
            template,
            ConfSummary {
                ctrl_interface: Some("/run/wpa_supplicant".into()),
                update_config: true,
                country: Some("TW".into()),
                networks: 1,
            }
        );
        let image = parse_config(&fixture("etc-wpa_supplicant.conf"));
        assert_eq!(
            image.ctrl_interface.as_deref(),
            Some("/var/run/wpa_supplicant")
        );
        assert!(!image.update_config);
        assert_eq!(image.country, None);
        let tricky = parse_config(
            "  # comment\n\tctrl_interface=DIR=/var/run/wpa_supplicant GROUP=0 # c\nupdate_config=0\ncountry=fr\nnetwork={\n country=US\n psk=\"a#b\" # x\n}\ncountry=D\n",
        );
        assert_eq!(
            tricky.ctrl_interface.as_deref(),
            Some("DIR=/var/run/wpa_supplicant GROUP=0")
        );
        assert!(!tricky.update_config);
        // the later one-letter value is not a country
        assert_eq!(tricky.country, None);
        assert_eq!(tricky.networks, 1);
        assert_eq!(
            ctrl_dir("DIR=/var/run/wpa_supplicant GROUP=0"),
            "/var/run/wpa_supplicant"
        );
        assert_eq!(ctrl_dir("DIR=/x"), "/x");
        assert_eq!(ctrl_dir("/run/wpa_supplicant"), "/run/wpa_supplicant");
        assert_eq!(config_line_data("psk=\"a#b\" # c"), Some("psk=\"a#b\""));
        assert_eq!(config_line_data("ssid=\"x # y"), Some("ssid=\"x"));
        assert_eq!(config_line_data("   "), None);
    }

    #[test]
    fn globals_are_set_in_place() {
        let template = fixture("_wpa_supplicant.conf");
        let fr = set_global(&template, "country", "FR");
        assert_eq!(fr, template.replace("country=TW", "country=FR"));
        let image = fixture("etc-wpa_supplicant.conf");
        assert_eq!(
            set_global(&image, "country", "DE"),
            "ctrl_interface=/var/run/wpa_supplicant\nap_scan=1\ncountry=DE\n\nnetwork={\n  key_mgmt=NONE\n}\n"
        );
        assert_eq!(
            set_global(
                "network={\nssid=\"a\"\n}\n",
                "ctrl_interface",
                "/run/wpa_supplicant"
            ),
            "ctrl_interface=/run/wpa_supplicant\nnetwork={\nssid=\"a\"\n}\n"
        );
        // duplicates are folded into the first
        assert_eq!(
            set_global("country=US\nx=1\ncountry=GB\n", "country", "FR"),
            "country=FR\nx=1\n"
        );
        let first = first_time_config(Some("FR"));
        assert_eq!(
            first,
            "ctrl_interface=/run/wpa_supplicant\nupdate_config=1\ncountry=FR\n"
        );
        let s = parse_config(&first);
        assert!(s.update_config && s.country.as_deref() == Some("FR"));
        assert_eq!(normalize_country(" fr "), Some("FR".into()));
        assert_eq!(normalize_country("ZZ"), None);
        assert_eq!(normalize_country("F1"), None);
        assert_eq!(normalize_country("FRA"), None);
    }

    #[test]
    fn keys_are_validated_and_never_printed() {
        assert!(matches!(
            NetworkKey::parse("password"),
            Ok(NetworkKey::Passphrase(_))
        ));
        assert!(NetworkKey::parse("short").is_err());
        assert!(NetworkKey::parse(&"a".repeat(64)).is_ok());
        assert!(
            matches!(NetworkKey::parse(&"ab".repeat(32)), Ok(NetworkKey::Psk(p)) if p == [0xab; 32])
        );
        assert!(NetworkKey::parse(&"g".repeat(64)).is_err());
        assert!(NetworkKey::parse("pass\nword").is_err());
        assert!(NetworkKey::parse("pässword").is_err());
        let net = NewNetwork {
            ssid: b"Home".to_vec(),
            key: NetworkKey::Passphrase("secret-passphrase".into()),
            hidden: false,
            sae: false,
        };
        assert!(!format!("{net:?}").contains("secret"));
        assert!(!format!("{:?}", WifiCommand::Add(net.clone())).contains("secret"));
        assert!(net.validate().is_ok());
        assert!(
            NewNetwork {
                ssid: vec![],
                ..net.clone()
            }
            .validate()
            .is_err()
        );
        assert!(
            NewNetwork {
                ssid: vec![b'a'; 33],
                ..net
            }
            .validate()
            .is_err()
        );
        assert_eq!(redact("SET_NETWORK 0 psk \"secret\""), "SET_NETWORK 0 psk");
        assert_eq!(redact("SET country FR"), "SET country FR");
    }

    // ---- a fake wpa_supplicant ----

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    struct FakeNet {
        id: u32,
        ssid: Vec<u8>,
        psk: Option<String>,
        key_mgmt: Option<String>,
        scan_ssid: bool,
        disabled: bool,
    }

    /// What the fake daemon knows.
    #[derive(Default)]
    struct Model {
        nets: Vec<FakeNet>,
        next_id: u32,
        current: Option<u32>,
        country: Option<String>,
        update_config: bool,
        /// The networks at each `SAVE_CONFIG`.
        saved: Vec<Vec<FakeNet>>,
        /// The passphrase that "works".
        good_psk: String,
        sae: bool,
        attached: Vec<SocketAddr>,
        log: Vec<String>,
        /// Reply nothing to these commands.
        mute: Vec<String>,
        /// Answer `FAIL` to commands starting with these.
        refuse: Vec<String>,
        /// `SELECT_NETWORK` gives no outcome event (out of range).
        silent: bool,
    }

    impl Model {
        fn new() -> Self {
            Self {
                update_config: true,
                good_psk: "\"correct horse\"".into(),
                ..Self::default()
            }
        }

        fn list(&self) -> String {
            let mut s = String::from("network id / ssid / bssid / flags\n");
            for n in &self.nets {
                let mut flags = String::new();
                if self.current == Some(n.id) {
                    flags.push_str("[CURRENT]");
                }
                if n.disabled {
                    flags.push_str("[DISABLED]");
                }
                s.push_str(&format!(
                    "{}\t{}\tany\t{flags}\n",
                    n.id,
                    printf_encode(&n.ssid)
                ));
            }
            s
        }

        fn net(&mut self, id: &str) -> Option<&mut FakeNet> {
            let id: u32 = id.parse().ok()?;
            self.nets.iter_mut().find(|n| n.id == id)
        }

        /// The reply and the events (`before` the reply, `after` it).
        fn handle(&mut self, cmd: &str) -> (Option<String>, Vec<String>, Vec<String>, bool) {
            self.log.push(cmd.to_owned());
            if self.mute.iter().any(|m| m == cmd) {
                return (None, vec![], vec![], false);
            }
            if self.refuse.iter().any(|m| cmd.starts_with(m.as_str())) {
                return (Some("FAIL\n".into()), vec![], vec![], false);
            }
            let ok = || Some("OK\n".to_owned());
            let fail = || Some("FAIL\n".to_owned());
            let (word, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
            match word {
                "PING" => (Some("PONG\n".into()), vec![], vec![], false),
                "ATTACH" | "DETACH" => (ok(), vec![], vec![], false),
                "SCAN" => (
                    ok(),
                    vec!["<3>CTRL-EVENT-SCAN-STARTED ".into()],
                    vec!["<3>CTRL-EVENT-SCAN-RESULTS ".into()],
                    false,
                ),
                "SCAN_RESULTS" => (Some(fixture("wpa-scan-results.txt")), vec![], vec![], false),
                "LIST_NETWORKS" => (Some(self.list()), vec![], vec![], false),
                "ADD_NETWORK" => {
                    let id = self.next_id;
                    self.next_id += 1;
                    self.nets.push(FakeNet {
                        id,
                        disabled: true,
                        ..FakeNet::default()
                    });
                    (Some(format!("{id}\n")), vec![], vec![], false)
                }
                "SET_NETWORK" => {
                    let mut f = rest.splitn(3, ' ');
                    let (id, name, value) =
                        (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
                    let sae = self.sae;
                    let Some(n) = self.net(id) else {
                        return (fail(), vec![], vec![], false);
                    };
                    match name {
                        "ssid" => {
                            n.ssid = (0..value.len() / 2)
                                .map(|i| u8::from_str_radix(&value[2 * i..2 * i + 2], 16).unwrap())
                                .collect()
                        }
                        "psk" => n.psk = Some(value.to_owned()),
                        "key_mgmt" if value.contains("SAE") && !sae => {
                            return (fail(), vec![], vec![], false);
                        }
                        "key_mgmt" => n.key_mgmt = Some(value.to_owned()),
                        "scan_ssid" => n.scan_ssid = value == "1",
                        "ieee80211w" => {}
                        _ => return (fail(), vec![], vec![], false),
                    }
                    (ok(), vec![], vec![], false)
                }
                "SELECT_NETWORK" => {
                    let id: u32 = rest.parse().unwrap();
                    if !self.nets.iter().any(|n| n.id == id) {
                        return (fail(), vec![], vec![], false);
                    }
                    for n in &mut self.nets {
                        n.disabled = n.id != id;
                    }
                    if self.silent {
                        return (ok(), vec![], vec![], false);
                    }
                    let n = self.nets.iter().find(|n| n.id == id).unwrap().clone();
                    let works = n.key_mgmt.as_deref() == Some("NONE")
                        || n.psk.as_deref() == Some(&self.good_psk);
                    let event = if works {
                        self.current = Some(id);
                        format!(
                            "<3>CTRL-EVENT-CONNECTED - Connection to a0:b1:c2:d3:e4:f5 completed [id={id} id_str=]"
                        )
                    } else {
                        self.current = None;
                        format!(
                            "<3>CTRL-EVENT-SSID-TEMP-DISABLED id={id} ssid=\"{}\" auth_failures=1 duration=10 reason=WRONG_KEY",
                            printf_encode(&n.ssid)
                        )
                    };
                    (ok(), vec![], vec![event], false)
                }
                "ENABLE_NETWORK" => {
                    let id = rest.split(' ').next().unwrap();
                    match self.net(id) {
                        Some(n) => {
                            n.disabled = false;
                            (ok(), vec![], vec![], false)
                        }
                        None => (fail(), vec![], vec![], false),
                    }
                }
                "REMOVE_NETWORK" => {
                    let id: u32 = rest.parse().unwrap();
                    let before = self.nets.len();
                    self.nets.retain(|n| n.id != id);
                    if self.current == Some(id) {
                        self.current = None;
                    }
                    if self.nets.len() == before {
                        (fail(), vec![], vec![], false)
                    } else {
                        (ok(), vec![], vec![], false)
                    }
                }
                "STATUS" => {
                    let s = match self
                        .current
                        .and_then(|id| self.nets.iter().find(|n| n.id == id))
                    {
                        Some(n) => format!(
                            "bssid=a0:b1:c2:d3:e4:f5\nfreq=5180\nssid={}\nid={}\nmode=station\nkey_mgmt=WPA2-PSK\nwpa_state=COMPLETED\nip_address=192.168.1.42\naddress=00:e0:4c:12:34:56\n",
                            printf_encode(&n.ssid),
                            n.id
                        ),
                        None => "wpa_state=DISCONNECTED\naddress=00:e0:4c:12:34:56\n".into(),
                    };
                    (Some(s), vec![], vec![], false)
                }
                "SIGNAL_POLL" => {
                    if self.current.is_some() {
                        (Some(fixture("wpa-signal-poll.txt")), vec![], vec![], false)
                    } else {
                        (fail(), vec![], vec![], false)
                    }
                }
                "SET" => match rest.split_once(' ') {
                    Some(("country", cc)) => {
                        self.country = Some(cc.to_owned());
                        (
                            ok(),
                            vec![format!(
                                "<3>CTRL-EVENT-REGDOM-CHANGE init=USER type=COUNTRY alpha2={cc}"
                            )],
                            vec![],
                            false,
                        )
                    }
                    Some(("update_config", v)) => {
                        self.update_config = v == "1";
                        (ok(), vec![], vec![], false)
                    }
                    _ => (fail(), vec![], vec![], false),
                },
                "GET" => match self.country.clone() {
                    Some(cc) if rest == "country" => (Some(cc), vec![], vec![], false),
                    _ => (fail(), vec![], vec![], false),
                },
                "SAVE_CONFIG" => {
                    if !self.update_config {
                        return (fail(), vec![], vec![], false);
                    }
                    self.saved.push(self.nets.clone());
                    (ok(), vec![], vec![], false)
                }
                "DISCONNECT" => {
                    self.current = None;
                    (ok(), vec![], vec!["<3>CTRL-EVENT-DISCONNECTED bssid=a0:b1:c2:d3:e4:f5 reason=3 locally_generated=1".into()], false)
                }
                "RECONNECT" => (ok(), vec![], vec![], false),
                "TERMINATE" => (
                    ok(),
                    vec![],
                    vec!["<3>CTRL-EVENT-TERMINATING ".into()],
                    true,
                ),
                _ => (Some("UNKNOWN COMMAND\n".into()), vec![], vec![], false),
            }
        }
    }

    /// A fake daemon on a control socket path.
    struct FakeWpa {
        path: PathBuf,
        model: Arc<Mutex<Model>>,
        thread: Option<JoinHandle<()>>,
    }

    impl FakeWpa {
        fn start(path: &Path, model: Model) -> Self {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let _ = fs::remove_file(path);
            let sock = UnixDatagram::bind(path).unwrap();
            let model = Arc::new(Mutex::new(model));
            let m = Arc::clone(&model);
            let owned = path.to_path_buf();
            let thread = std::thread::spawn(move || {
                let mut buf = vec![0u8; 4096];
                loop {
                    let Ok((n, from)) = sock.recv_from(&mut buf) else {
                        return;
                    };
                    let cmd = String::from_utf8_lossy(&buf[..n]).into_owned();
                    if cmd == "FAKE-QUIT" {
                        let _ = fs::remove_file(&owned);
                        return;
                    }
                    let mut model = m.lock().unwrap();
                    match cmd.as_str() {
                        "ATTACH" => model.attached.push(from.clone()),
                        "DETACH" => model.attached.clear(),
                        _ => {}
                    }
                    let (reply, before, after, quit) = model.handle(&cmd);
                    let send_events = |events: &[String], model: &Model| {
                        for e in events {
                            for a in &model.attached {
                                let _ = sock.send_to_addr(e.as_bytes(), a);
                            }
                        }
                    };
                    send_events(&before, &model);
                    if let Some(r) = reply {
                        let _ = sock.send_to_addr(r.as_bytes(), &from);
                    }
                    send_events(&after, &model);
                    if quit {
                        let _ = fs::remove_file(&owned);
                        return;
                    }
                }
            });
            Self {
                path: path.to_path_buf(),
                model,
                thread: Some(thread),
            }
        }

        fn log(&self) -> Vec<String> {
            self.model.lock().unwrap().log.clone()
        }

        fn with<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
            f(&mut self.model.lock().unwrap())
        }
    }

    impl Drop for FakeWpa {
        fn drop(&mut self) {
            if let Ok(s) = UnixDatagram::unbound() {
                let _ = s.send_to(b"FAKE-QUIT", &self.path);
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    /// A MiSTer with a Wi-Fi dongle (`wlan0`).
    fn fake_mister(base: &Path) -> Roots {
        let r = Roots::under(base);
        fs::create_dir_all(r.sys.join("class/net/wlan0/wireless")).unwrap();
        fs::create_dir_all(r.sys.join("class/net/eth0")).unwrap();
        fs::create_dir_all(r.media_fat.join("linux")).unwrap();
        fs::create_dir_all(r.proc_dir.join("sys/kernel")).unwrap();
        r
    }

    fn socket(r: &Roots) -> PathBuf {
        r.map("/run/wpa_supplicant/wlan0")
    }

    #[test]
    fn requests_skip_events_and_time_out() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let fake = FakeWpa::start(&socket(&r), Model::new());
        let mut c = WpaCtrl::open(&socket(&r)).unwrap();
        assert!(c.ping());
        c.attach().unwrap();
        // SCAN-STARTED arrives before the reply, SCAN-RESULTS after it
        assert!(c.scan().unwrap());
        let mut events = Vec::new();
        for _ in 0..100 {
            c.read_events(&mut events).unwrap();
            if events.len() >= 2 {
                break;
            }
            poll_wait(c.as_fd(), 100).unwrap();
        }
        assert_eq!(
            events,
            ["<3>CTRL-EVENT-SCAN-STARTED ", "<3>CTRL-EVENT-SCAN-RESULTS "]
        );
        assert_eq!(c.scan_results().unwrap().len(), 7);
        // no answer: timed out, and the stale reply never comes back
        fake.with(|m| m.mute.push("STATUS".into()));
        c.set_timeout(50);
        let e = c.status().unwrap_err();
        assert!(matches!(&e, WpaError::Io(io) if io.kind() == io::ErrorKind::TimedOut));
        assert!(e.is_disconnect());
        c.set_timeout(REQUEST_TIMEOUT_MS);
        assert!(c.ping());
        c.detach().unwrap();
        assert!(!c.is_attached());
        // a stopped wait gives up at once
        assert!(matches!(
            c.request_with("STATUS", &mut |_, _| Ok(Wait::Stop)),
            Err(WpaError::Stopped)
        ));
        drop(fake);
        assert!(!c.ping());
        assert!(matches!(connect_to(&socket(&r)), Err(WpaError::NotRunning)));
    }

    #[test]
    fn adding_networks_sets_each_field() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let fake = FakeWpa::start(&socket(&r), Model::new());
        let mut c = WpaCtrl::open(&socket(&r)).unwrap();
        let psk = NewNetwork {
            ssid: "Café".as_bytes().to_vec(),
            key: NetworkKey::Passphrase("correct horse".into()),
            hidden: true,
            sae: true,
        };
        assert_eq!(c.add_network(&psk).unwrap(), 0);
        let open = NewNetwork {
            ssid: b"Guest".to_vec(),
            key: NetworkKey::Open,
            hidden: false,
            sae: false,
        };
        assert_eq!(c.add_network(&open).unwrap(), 1);
        let raw = NewNetwork {
            ssid: b"Raw".to_vec(),
            key: NetworkKey::Psk([0x11; 32]),
            hidden: false,
            sae: false,
        };
        assert_eq!(c.add_network(&raw).unwrap(), 2);
        let log = fake.log();
        assert_eq!(
            log,
            [
                "ADD_NETWORK",
                "SET_NETWORK 0 ssid 436166c3a9",
                "SET_NETWORK 0 psk \"correct horse\"",
                "SET_NETWORK 0 key_mgmt WPA-PSK SAE",
                "SET_NETWORK 0 key_mgmt WPA-PSK",
                "SET_NETWORK 0 scan_ssid 1",
                "ADD_NETWORK",
                "SET_NETWORK 1 ssid 4775657374",
                "SET_NETWORK 1 key_mgmt NONE",
                "ADD_NETWORK",
                "SET_NETWORK 2 ssid 526177",
                &format!("SET_NETWORK 2 psk {}", "11".repeat(32)),
            ]
        );
        let nets = c.list_networks().unwrap();
        assert_eq!(nets.len(), 3);
        assert_eq!(nets[0].ssid, "Café".as_bytes());
        // a refused value removes the half-made network
        fake.with(|m| m.refuse.push("SET_NETWORK 3 scan_ssid".into()));
        let bad = NewNetwork {
            ssid: b"x".to_vec(),
            key: NetworkKey::Open,
            hidden: true,
            sae: false,
        };
        assert!(matches!(
            c.add_network(&bad),
            Err(WpaError::Failed { ref command, .. }) if command == "SET_NETWORK 3 scan_ssid"
        ));
        assert_eq!(
            fake.log().last().map(String::as_str),
            Some("REMOVE_NETWORK 3")
        );
        assert_eq!(c.list_networks().unwrap().len(), 3);
        assert!(matches!(c.remove_network(3), Err(WpaError::Failed { .. })));
        // with SAE support, WPA3 is kept
        fake.with(|m| m.sae = true);
        assert_eq!(c.add_network(&psk).unwrap(), 4);
        assert!(fake.log().ends_with(&[
            "SET_NETWORK 4 key_mgmt WPA-PSK SAE".to_owned(),
            "SET_NETWORK 4 ieee80211w 1".to_owned(),
            "SET_NETWORK 4 scan_ssid 1".to_owned()
        ]));
        // country and save
        c.set_country("de").unwrap();
        assert_eq!(c.country().unwrap().as_deref(), Some("DE"));
        assert!(c.set_country("ZZ").is_err());
        fake.with(|m| m.update_config = false);
        c.save_config().unwrap();
        assert!(fake.log().ends_with(&[
            "SAVE_CONFIG".to_owned(),
            "SET update_config 1".to_owned(),
            "SAVE_CONFIG".to_owned()
        ]));
        assert_eq!(fake.with(|m| m.saved.len()), 1);
    }

    #[test]
    fn starting_writes_the_first_configuration_and_execs_the_daemon() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let ops = FakeOps::new();
        let daemon: Arc<Mutex<Option<FakeWpa>>> = Arc::new(Mutex::new(None));
        {
            let daemon = Arc::clone(&daemon);
            let sock = socket(&r);
            *ops.on_run.lock().unwrap() = Some(Box::new(move |_, _| {
                *daemon.lock().unwrap() = Some(FakeWpa::start(&sock, Model::new()));
                0
            }));
        }
        assert!(matches!(
            start(&r, &ops, "wlan0;", None),
            Err(WpaError::Invalid(_))
        ));
        let mut ctrl = start(&r, &ops, "wlan0", Some("fr")).unwrap();
        assert!(ctrl.ping());
        assert_eq!(
            fs::read_to_string(config_path(&r)).unwrap(),
            "ctrl_interface=/run/wpa_supplicant\nupdate_config=1\ncountry=FR\n"
        );
        let conf = config_path(&r).display().to_string();
        let pid = r.map("/run/wpa_supplicant.wlan0.pid").display().to_string();
        assert_eq!(
            ops.calls(),
            [format!(
                "run {} -s -B -P {pid} -i wlan0 -D nl80211,wext -c {conf}",
                r.map(WPA_SUPPLICANT).display()
            )]
        );
        // running: no second exec
        let ops2 = FakeOps::new();
        start(&r, &ops2, "wlan0", None).unwrap();
        assert!(ops2.calls().is_empty());
        // off: TERMINATE and the file put aside; on again: put back
        disable(&r, Some(&mut ctrl)).unwrap();
        assert!(!config_path(&r).exists());
        assert!(disabled_config_path(&r).is_file());
        assert!(set_country_in_file(&r, "gb").unwrap());
        drop(daemon.lock().unwrap().take());
        start(&r, &ops, "wlan0", Some("US")).unwrap();
        assert!(!disabled_config_path(&r).exists());
        assert_eq!(
            fs::read_to_string(config_path(&r)).unwrap(),
            "ctrl_interface=/run/wpa_supplicant\nupdate_config=1\ncountry=GB\n"
        );
        drop(daemon.lock().unwrap().take());
    }

    #[test]
    fn a_daemon_without_control_socket_is_restarted() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        // the image's own file: no update_config; here not even a socket
        fs::write(
            config_path(&r),
            "ap_scan=1\n\nnetwork={\n  ssid=\"Home\"\n  psk=\"pw-pw-pw-pw\"\n}\n",
        )
        .unwrap();
        fs::create_dir_all(r.map("/run")).unwrap();
        fs::write(r.map("/run/wpa_supplicant.wlan0.pid"), "77\n").unwrap();
        fs::create_dir_all(r.proc_dir.join("77")).unwrap();
        fs::write(r.proc_dir.join("77/comm"), "wpa_supplicant\n").unwrap();
        let ops = FakeOps::new();
        let daemon: Arc<Mutex<Option<FakeWpa>>> = Arc::new(Mutex::new(None));
        {
            let daemon = Arc::clone(&daemon);
            let sock = socket(&r);
            *ops.on_run.lock().unwrap() = Some(Box::new(move |_, _| {
                *daemon.lock().unwrap() = Some(FakeWpa::start(&sock, Model::new()));
                0
            }));
        }
        start(&r, &ops, "wlan0", None).unwrap();
        assert_eq!(
            fs::read_to_string(config_path(&r)).unwrap(),
            "ap_scan=1\nctrl_interface=/run/wpa_supplicant\n\nnetwork={\n  ssid=\"Home\"\n  psk=\"pw-pw-pw-pw\"\n}\n"
        );
        let calls = ops.calls();
        assert_eq!(calls[0], "terminate 77");
        assert!(calls[1].starts_with("run "));
        drop(daemon.lock().unwrap().take());
        // nothing answers after the exec: not running
        let ops = FakeOps::new();
        assert!(matches!(
            start(&r, &ops, "wlan0", None),
            Err(WpaError::NotRunning)
        ));
    }

    // ---- the menu's worker ----

    fn wait_state(m: &WifiMonitor, what: &str, pred: impl Fn(&WifiState) -> bool) -> WifiState {
        let mut last = None;
        for _ in 0..1000 {
            if let Some(s) = m.take() {
                if pred(&s) {
                    return s;
                }
                last = Some(s);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("no state with {what}; last: {last:?}");
    }

    fn running_mister(base: &Path, model: Model) -> (Roots, FakeWpa) {
        let r = fake_mister(base);
        fs::write(config_path(&r), fixture("_wpa_supplicant.conf")).unwrap();
        let fake = FakeWpa::start(&socket(&r), model);
        (r, fake)
    }

    fn home_model() -> Model {
        let mut m = Model::new();
        m.nets.push(FakeNet {
            id: 0,
            ssid: b"Home".to_vec(),
            psk: Some("\"correct horse\"".into()),
            ..FakeNet::default()
        });
        m.nets.push(FakeNet {
            id: 1,
            ssid: b"Office".to_vec(),
            psk: Some("\"office-pass\"".into()),
            ..FakeNet::default()
        });
        m.next_id = 2;
        m.current = Some(0);
        m.country = Some("TW".into());
        m
    }

    #[test]
    fn the_monitor_reports_status_and_scans_on_events() {
        let t = tempfile::tempdir().unwrap();
        let (r, fake) = running_mister(t.path(), home_model());
        let m = WifiMonitor::start(r.clone(), Arc::new(FakeOps::new()), None).unwrap();
        let s = wait_state(&m, "status", |s| s.status.is_some());
        assert_eq!(s.interface.as_deref(), Some("wlan0"));
        assert!(s.enabled && s.running);
        assert!(s.status.as_ref().unwrap().is_connected());
        assert_eq!(s.signal.unwrap().rssi, Some(-48));
        assert_eq!(s.networks.len(), 2);
        assert_eq!(s.country.as_deref(), Some("TW"));
        m.send(WifiCommand::Scan);
        let s = wait_state(&m, "scan results", |s| !s.scan.is_empty() && !s.scanning);
        assert_eq!(s.scan.len(), 7);
        m.send(WifiCommand::SetCountry("fr".into()));
        let s = wait_state(&m, "country", |s| s.country.as_deref() == Some("FR"));
        assert!(s.notices.is_empty());
        drop(m);
        wait_closed();
        let log = fake.log();
        assert!(log.contains(&"ATTACH".to_owned()));
        assert!(log.contains(&"SET country FR".to_owned()));
        assert_eq!(log.last().map(String::as_str), Some("DETACH"));
        assert_eq!(fake.with(|m| m.saved.len()), 1);
    }

    /// The worker also gives NETWORK SETTINGS its network status (one
    /// thread for the screen), with or without wpa_supplicant.
    #[test]
    fn the_monitor_gives_the_network_status() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        fs::write(r.proc_dir.join("sys/kernel/hostname"), "MiSTer\n").unwrap();
        let m = WifiMonitor::start(r, Arc::new(FakeOps::new()), None).unwrap();
        let mut status = None;
        for _ in 0..1000 {
            status = m.take_net();
            if status.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let status = status.expect("no network status");
        assert_eq!(status.hostname.as_deref(), Some("MiSTer"));
        assert!(status.interfaces.iter().any(|i| i.name == "eth0"));
        // taken: nothing new until the kernel reports a change
        assert!(m.take_net().is_none());
        drop(m);
        wait_closed();
    }

    #[test]
    fn adding_a_network_connects_replaces_and_saves() {
        let t = tempfile::tempdir().unwrap();
        let (r, fake) = running_mister(t.path(), home_model());
        let m = WifiMonitor::start(r, Arc::new(FakeOps::new()), None).unwrap();
        wait_state(&m, "status", |s| s.status.is_some());
        // a new key for Home: the old entry goes once the new one connects
        m.send(WifiCommand::Add(NewNetwork {
            ssid: b"Home".to_vec(),
            key: NetworkKey::Passphrase("correct horse".into()),
            hidden: false,
            sae: false,
        }));
        let s = wait_state(&m, "connected", |s| {
            s.notices
                .iter()
                .any(|n| matches!(&n.kind, NoticeKind::Connected { ssid } if ssid == b"Home"))
        });
        let s = if s.networks.len() == 2 {
            s
        } else {
            wait_state(&m, "networks", |s| s.networks.len() == 2)
        };
        assert_eq!(s.networks.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 2]);
        // Office enabled again, and saved like that
        assert!(s.networks.iter().all(|n| !n.disabled));
        let saved = fake.with(|m| m.saved.clone());
        assert_eq!(saved.len(), 1);
        assert_eq!(
            saved[0]
                .iter()
                .map(|n| (n.id, n.disabled))
                .collect::<Vec<_>>(),
            [(1, false), (2, false)]
        );
        let log = fake.log();
        let select = log.iter().position(|c| c == "SELECT_NETWORK 2").unwrap();
        assert!(log[select..].contains(&"ENABLE_NETWORK 1 no-connect".to_owned()));
        assert!(log[select..].contains(&"REMOVE_NETWORK 0".to_owned()));
        drop(m);
        wait_closed();
    }

    #[test]
    fn a_wrong_key_removes_the_new_network_and_keeps_the_old_ones() {
        let t = tempfile::tempdir().unwrap();
        let (r, fake) = running_mister(t.path(), home_model());
        let m = WifiMonitor::start(r, Arc::new(FakeOps::new()), None).unwrap();
        wait_state(&m, "status", |s| s.status.is_some());
        m.send(WifiCommand::Add(NewNetwork {
            ssid: b"Office".to_vec(),
            key: NetworkKey::Passphrase("wrong password".into()),
            hidden: false,
            sae: false,
        }));
        let s = wait_state(&m, "wrong key", |s| {
            s.notices
                .iter()
                .any(|n| matches!(&n.kind, NoticeKind::WrongKey { ssid } if ssid == b"Office"))
        });
        let s = if s.networks.len() == 2 {
            s
        } else {
            wait_state(&m, "networks", |s| s.networks.len() == 2)
        };
        assert_eq!(s.networks.iter().map(|n| n.id).collect::<Vec<_>>(), [0, 1]);
        assert!(s.networks.iter().all(|n| !n.disabled));
        let seq = s.notices.last().unwrap().seq;
        assert_eq!(s.notices_after(seq).count(), 0);
        // nothing persistent changed: no save
        assert!(fake.with(|m| m.saved.is_empty()));
        // forgetting saves
        m.send(WifiCommand::Forget(1));
        wait_state(&m, "forgotten", |s| s.networks.len() == 1);
        drop(m);
        wait_closed();
        assert_eq!(fake.with(|m| m.saved.len()), 1);
        assert!(fake.log().contains(&"REMOVE_NETWORK 2".to_owned()));
    }

    #[test]
    fn every_waiter_waits_for_the_workers_another_one_joins() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static DONE: AtomicBool = AtomicBool::new(false);
        let worker = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            DONE.store(true, Ordering::SeqCst);
        });
        CLOSING.lock().unwrap().threads.push(worker);
        // one waiter takes the worker, the other finds the list empty
        let first = std::thread::spawn(wait_closed);
        std::thread::sleep(std::time::Duration::from_millis(50));
        wait_closed();
        assert!(DONE.load(Ordering::SeqCst));
        first.join().unwrap();
    }

    #[test]
    fn closing_during_an_attempt_keeps_the_new_network() {
        let t = tempfile::tempdir().unwrap();
        let mut model = home_model();
        // the select gets no outcome: the attempt is still pending
        model.silent = true;
        let (r, fake) = running_mister(t.path(), model);
        let m = WifiMonitor::start(r, Arc::new(FakeOps::new()), None).unwrap();
        wait_state(&m, "status", |s| s.status.is_some());
        m.send(WifiCommand::Add(NewNetwork {
            ssid: b"Cafe".to_vec(),
            key: NetworkKey::Open,
            hidden: true,
            sae: false,
        }));
        wait_state(&m, "added", |s| s.networks.len() == 3);
        drop(m);
        wait_closed();
        let saved = fake.with(|m| m.saved.clone());
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].iter().map(|n| n.id).collect::<Vec<_>>(), [0, 1, 2]);
        assert!(saved[0].iter().all(|n| !n.disabled));
        assert!(saved[0][2].scan_ssid);
    }

    #[test]
    fn enable_and_disable_from_the_menu() {
        let t = tempfile::tempdir().unwrap();
        let r = fake_mister(t.path());
        let ops = Arc::new(FakeOps::new());
        let daemon: Arc<Mutex<Option<FakeWpa>>> = Arc::new(Mutex::new(None));
        {
            let daemon = Arc::clone(&daemon);
            let sock = socket(&r);
            *ops.on_run.lock().unwrap() = Some(Box::new(move |_, _| {
                *daemon.lock().unwrap() = Some(FakeWpa::start(&sock, Model::new()));
                0
            }));
        }
        let m = WifiMonitor::start(r.clone(), ops.clone(), None).unwrap();
        let s = wait_state(&m, "first state", |_| true);
        assert!(!s.enabled && !s.running);
        // the country chosen while off is used for the first configuration
        m.send(WifiCommand::SetCountry("jp".into()));
        wait_state(&m, "country", |s| s.country.as_deref() == Some("JP"));
        m.send(WifiCommand::Enable { country: None });
        let s = wait_state(&m, "running", |s| s.running && s.status.is_some());
        assert!(s.enabled);
        assert!(
            fs::read_to_string(config_path(&r))
                .unwrap()
                .contains("country=JP")
        );
        m.send(WifiCommand::Disable);
        let s = wait_state(&m, "off", |s| !s.running && !s.enabled);
        assert!(s.networks.is_empty());
        assert!(disabled_config_path(&r).is_file());
        drop(m);
        wait_closed();
        let fake = daemon.lock().unwrap().take().unwrap();
        assert!(fake.log().contains(&"TERMINATE".to_owned()));
    }

    #[test]
    fn no_adapter() {
        let t = tempfile::tempdir().unwrap();
        let r = Roots::under(t.path());
        let m = WifiMonitor::start(r, Arc::new(FakeOps::new()), None).unwrap();
        let s = wait_state(&m, "first state", |_| true);
        assert_eq!(s.interface, None);
        m.send(WifiCommand::Enable { country: None });
        let s = wait_state(&m, "notice", |s| !s.notices.is_empty());
        assert_eq!(s.notices[0].kind, NoticeKind::NoInterface);
        m.send(WifiCommand::Scan);
        let s = wait_state(&m, "scan failure", |s| s.notices.len() == 2);
        assert!(matches!(
            s.notices[1].kind,
            NoticeKind::Failed { action: "scan", .. }
        ));
    }
}
