//! `/media/fat/linux/u-boot.txt` and the Ethernet MAC address.
//!
//! MiSTer's u-boot loads `/linux/u-boot.txt` from the SD card and imports
//! it as text (`env import -t`) before booting Linux. The file overrides
//! u-boot variables: `ethaddr` (the MAC address the kernel gives `eth0`;
//! the built-in default is `02:03:04:05:06:07`, the same on every board)
//! and `v` (extra kernel arguments, `u-boot.txt_example` ships
//! `v=loglevel=4 usbhid.jspoll=1 xpad.cpoll=1`).
//!
//! The import (`himport_r`): one `name=value` per line, leading blanks
//! skipped, `#` lines are comments, `name` or `name=` deletes the
//! variable, later lines override earlier ones; the value runs to the end
//! of the line (a CR included: the import has no `-r`).
//!
//! The Scripts' `mac_address_change.sh` **overwrites** the whole file with
//! `ethaddr=<random>`, dropping `v=` and anything else, and only clears
//! the two low bits of the first octet, which gives a unicast but
//! *universally administered* address (one that belongs to a
//! manufacturer). Fixed here: [`write_mac`] edits only the `ethaddr`
//! lines and keeps every other line; [`Mac::random`] sets the
//! locally-administered bit and clears the multicast bit, like the newer
//! `mac_address.sh` does for manual input.
//!
//! The new address applies at the next boot (u-boot reads the file);
//! [`MacStatus::pending`] tells the menu. Cost: one small read when the
//! menu opens (the file, under 100 bytes, and `eth0`'s sysfs address),
//! one atomic write of the file when the user applies a new address.

use std::io;
use std::path::{Path, PathBuf};

use super::Roots;
use super::atomic::write_atomic;

/// The file, under the SD card (`/media/fat`): u-boot always reads it from
/// the card, whatever Main's storage is.
pub const UBOOT_TXT: &str = "linux/u-boot.txt";

/// u-boot's built-in `ethaddr` (MiSTer's default environment), used when
/// the file sets none.
pub const DEFAULT_MAC: Mac = Mac([0x02, 0x03, 0x04, 0x05, 0x06, 0x07]);

/// The interface whose address `ethaddr` sets.
pub const ETH_IFACE: &str = "eth0";

/// The u-boot variable of the MAC address.
const ETHADDR: &str = "ethaddr";

/// An Ethernet MAC address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Mac(pub [u8; 6]);

/// Why a MAC address cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacError {
    /// Not six hexadecimal bytes separated by `:` or `-`.
    Syntax,
    /// The multicast bit (bit 0 of the first octet) is set; includes the
    /// broadcast address `FF:FF:FF:FF:FF:FF`.
    Multicast,
    /// `00:00:00:00:00:00`.
    Zero,
}

impl std::fmt::Display for MacError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            MacError::Syntax => "not a MAC address (six hexadecimal bytes)",
            MacError::Multicast => "a multicast address cannot be used",
            MacError::Zero => "the all-zero address cannot be used",
        })
    }
}

impl std::error::Error for MacError {}

impl Mac {
    /// `XX:XX:XX:XX:XX:XX` or `XX-XX-XX-XX-XX-XX`, case-insensitive,
    /// surrounding whitespace ignored (the separator must be the same
    /// throughout).
    pub fn parse(text: &str) -> Result<Mac, MacError> {
        let t = text.trim();
        let sep = if t.contains('-') { '-' } else { ':' };
        let mut out = [0u8; 6];
        let mut n = 0;
        for part in t.split(sep) {
            if n == 6 || part.len() != 2 || !part.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(MacError::Syntax);
            }
            out[n] = u8::from_str_radix(part, 16).map_err(|_| MacError::Syntax)?;
            n += 1;
        }
        if n != 6 {
            return Err(MacError::Syntax);
        }
        Ok(Mac(out))
    }

    /// Bit 0 of the first octet.
    pub fn is_multicast(self) -> bool {
        self.0[0] & 0x01 != 0
    }

    /// Bit 1 of the first octet: not a manufacturer's address.
    #[cfg(test)]
    pub fn is_locally_administered(self) -> bool {
        self.0[0] & 0x02 != 0
    }

    /// Whether `eth0` can use it (u-boot and the kernel refuse multicast
    /// and all-zero addresses).
    pub fn validate(self) -> Result<Mac, MacError> {
        if self.0 == [0; 6] {
            Err(MacError::Zero)
        } else if self.is_multicast() {
            Err(MacError::Multicast)
        } else {
            Ok(self)
        }
    }

    /// The same address made locally administered and unicast (what
    /// `mac_address.sh` suggests for manual input).
    #[cfg(test)]
    pub fn to_local_unicast(self) -> Mac {
        let mut m = self.0;
        m[0] = (m[0] & !0x01) | 0x02;
        Mac(m)
    }

    /// A random locally-administered unicast address (first octet
    /// `(x & 0xFC) | 0x02`), never all zero after the first octet.
    pub fn random() -> Mac {
        loop {
            let mut m: [u8; 6] = rand::random();
            m[0] = (m[0] & 0xFC) | 0x02;
            if m[1..] != [0; 5] {
                return Mac(m);
            }
        }
    }
}

impl std::fmt::Display for Mac {
    /// Upper-case with colons, as the Scripts write it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.0;
        write!(
            f,
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            m[0], m[1], m[2], m[3], m[4], m[5]
        )
    }
}

/// `u-boot.txt` as text, edited line by line (every other line, comment
/// and line ending is kept).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UbootEnv {
    /// The lines, each with its terminator (the last may have none).
    lines: Vec<Vec<u8>>,
}

/// What a line of the file is to `himport_r`.
enum Entry<'a> {
    /// `name=value` (value without the `\n`).
    Set(&'a [u8], &'a [u8]),
    /// `name` or `name=`: deletes the variable.
    Delete(&'a [u8]),
    /// Blank or `#` comment.
    Other,
}

fn entry(raw: &[u8]) -> Entry<'_> {
    let line = raw.strip_suffix(b"\n").unwrap_or(raw);
    let start = line
        .iter()
        .position(|&c| c != b' ' && c != b'\t')
        .unwrap_or(line.len());
    let line = &line[start..];
    if line.is_empty() || line[0] == b'#' {
        return Entry::Other;
    }
    match line.iter().position(|&c| c == b'=') {
        Some(eq) if eq + 1 < line.len() => Entry::Set(&line[..eq], &line[eq + 1..]),
        Some(eq) => Entry::Delete(&line[..eq]),
        None => Entry::Delete(line),
    }
}

impl UbootEnv {
    /// Splits the file into lines.
    pub fn from_bytes(data: &[u8]) -> Self {
        Self {
            lines: data
                .split_inclusive(|&c| c == b'\n')
                .map(<[u8]>::to_vec)
                .collect(),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.lines.concat()
    }

    /// The value u-boot ends up with for `name` (the last line setting or
    /// deleting it), as text; a trailing CR is not part of it here.
    pub fn get(&self, name: &str) -> Option<String> {
        let mut value = None;
        for raw in &self.lines {
            match entry(raw) {
                Entry::Set(n, v) if n == name.as_bytes() => {
                    let v = v.strip_suffix(b"\r").unwrap_or(v);
                    value = Some(String::from_utf8_lossy(v).into_owned());
                }
                Entry::Delete(n) if n == name.as_bytes() => value = None,
                _ => {}
            }
        }
        value
    }

    /// Sets `name` to `value`: every line setting or deleting it gets the
    /// new value (so the last one, which u-boot keeps, has it); without
    /// one, `name=value` is appended. Returns whether the text changed.
    pub fn set(&mut self, name: &str, value: &str) -> io::Result<bool> {
        let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, what.to_owned());
        if name.is_empty()
            || name.starts_with('#')
            || name
                .bytes()
                .any(|c| matches!(c, b'=' | b' ' | b'\t' | b'\r' | b'\n' | 0))
        {
            return Err(bad("invalid u-boot variable name"));
        }
        if value.is_empty() || value.bytes().any(|c| matches!(c, b'\r' | b'\n' | 0)) {
            return Err(bad("invalid u-boot variable value"));
        }
        let before = self.lines.clone();
        let mut found = false;
        for raw in &mut self.lines {
            let matches = match entry(raw) {
                Entry::Set(n, _) | Entry::Delete(n) => n == name.as_bytes(),
                Entry::Other => false,
            };
            if !matches {
                continue;
            }
            found = true;
            let indent = raw
                .iter()
                .position(|&c| c != b' ' && c != b'\t')
                .unwrap_or(0);
            let eol: &[u8] = if raw.ends_with(b"\r\n") {
                b"\r\n"
            } else if raw.ends_with(b"\n") {
                b"\n"
            } else {
                b""
            };
            let mut line = raw[..indent].to_vec();
            line.extend_from_slice(name.as_bytes());
            line.push(b'=');
            line.extend_from_slice(value.as_bytes());
            line.extend_from_slice(eol);
            *raw = line;
        }
        if !found {
            if let Some(last) = self.lines.last_mut()
                && !last.ends_with(b"\n")
            {
                last.push(b'\n');
            }
            self.lines.push(format!("{name}={value}\n").into_bytes());
        }
        Ok(self.lines != before)
    }
}

/// The MAC address state for the network menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacStatus {
    /// What `eth0` uses now (`/sys/class/net/eth0/address`); `None`
    /// without `eth0`.
    pub current: Option<Mac>,
    /// What the next boot will use: `u-boot.txt`'s `ethaddr`, else
    /// [`DEFAULT_MAC`]. `None` when the file's value is not a MAC address
    /// (u-boot would then keep its default, after an error).
    pub configured: Option<Mac>,
    /// Whether the file sets `ethaddr` at all.
    pub set_in_file: bool,
}

impl MacStatus {
    /// A new address was written and applies at the next boot.
    pub fn pending(&self) -> bool {
        self.current.is_some() && self.configured.is_some() && self.current != self.configured
    }

    /// The board uses the default address shared by every MiSTer.
    pub fn is_default(&self) -> bool {
        self.configured == Some(DEFAULT_MAC)
    }
}

/// The file's path.
pub fn uboot_txt(roots: &Roots) -> PathBuf {
    roots.media_fat.join(UBOOT_TXT)
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(d) => Ok(Some(d)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Reads the current and configured addresses.
pub fn mac_status(roots: &Roots) -> io::Result<MacStatus> {
    let env = read_optional(&uboot_txt(roots))?
        .map(|d| UbootEnv::from_bytes(&d))
        .unwrap_or_default();
    let value = env.get(ETHADDR);
    let configured = match &value {
        Some(v) => Mac::parse(v).ok(),
        None => Some(DEFAULT_MAC),
    };
    let current = super::read_line(&roots.sys.join("class/net").join(ETH_IFACE).join("address"))
        .and_then(|s| Mac::parse(&s).ok());
    Ok(MacStatus {
        current,
        configured,
        set_in_file: value.is_some(),
    })
}

/// Writes `mac` as `ethaddr` into `u-boot.txt` (created when missing,
/// every other line kept), atomically. Refuses multicast and all-zero
/// addresses. Returns whether the file changed. Applies at the next boot.
pub fn write_mac(roots: &Roots, mac: Mac) -> io::Result<bool> {
    let mac = mac
        .validate()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let path = uboot_txt(roots);
    // re-read just before writing: a script may have changed it
    let mut env = read_optional(&path)?
        .map(|d| UbootEnv::from_bytes(&d))
        .unwrap_or_default();
    if !env.set(ETHADDR, &mac.to_string())? {
        return Ok(false);
    }
    write_atomic(&path, &env.to_bytes(), None)?;
    log::info!("MiSTer: MAC address {mac} written to {}", path.display());
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `linux/u-boot.txt_example` of MiSTer Linux release 260912.
    const EXAMPLE: &str =
        include_str!("../../../../tests/fixtures/mister-system/u-boot.txt_example");

    #[test]
    fn mac_syntax_and_rules() {
        let m = Mac::parse("02:03:04:05:06:07").unwrap();
        assert_eq!(m, DEFAULT_MAC);
        assert_eq!(Mac::parse(" a2-0b-0c-0d-0e-0f\n").unwrap().0[0], 0xA2);
        assert_eq!(m.to_string(), "02:03:04:05:06:07");
        assert_eq!(Mac::parse("02:03:04:05:06"), Err(MacError::Syntax));
        assert_eq!(Mac::parse("02:03:04:05:06:07:08"), Err(MacError::Syntax));
        assert_eq!(Mac::parse("02:03-04:05:06:07"), Err(MacError::Syntax));
        assert_eq!(Mac::parse("2:3:4:5:6:7"), Err(MacError::Syntax));
        assert_eq!(Mac::parse("0g:03:04:05:06:07"), Err(MacError::Syntax));
        assert_eq!(Mac::parse(""), Err(MacError::Syntax));
        assert_eq!(Mac([0; 6]).validate(), Err(MacError::Zero));
        assert_eq!(Mac([0xFF; 6]).validate(), Err(MacError::Multicast));
        assert_eq!(
            Mac::parse("01:00:5E:00:00:01").unwrap().validate(),
            Err(MacError::Multicast)
        );
        assert!(m.validate().is_ok());
        assert!(m.is_locally_administered());
        let universal = Mac::parse("00:11:22:33:44:55").unwrap();
        assert!(!universal.is_locally_administered());
        assert_eq!(
            universal.to_local_unicast().to_string(),
            "02:11:22:33:44:55"
        );
        assert_eq!(
            Mac::parse("FF:11:22:33:44:55")
                .unwrap()
                .to_local_unicast()
                .0[0],
            0xFE
        );
        for _ in 0..200 {
            let r = Mac::random();
            assert!(r.is_locally_administered() && !r.is_multicast());
            assert!(r.validate().is_ok());
        }
    }

    #[test]
    fn env_as_uboot_imports_it() {
        let env = UbootEnv::from_bytes(
            b"# my settings\n  ethaddr=02:00:00:00:00:01\nethaddr=02:00:00:00:00:02\r\nv=a=b\n",
        );
        assert_eq!(env.get("ethaddr").as_deref(), Some("02:00:00:00:00:02"));
        assert_eq!(env.get("v").as_deref(), Some("a=b"));
        assert_eq!(env.get("missing"), None);
        // "name" and "name=" delete
        let env = UbootEnv::from_bytes(b"ethaddr=02:00:00:00:00:01\nethaddr=\n");
        assert_eq!(env.get("ethaddr"), None);
        let env = UbootEnv::from_bytes(b"ethaddr=02:00:00:00:00:01\n ethaddr\n");
        assert_eq!(env.get("ethaddr"), None);
        // comments are not variables
        let env = UbootEnv::from_bytes(b"#ethaddr=02:00:00:00:00:01\n");
        assert_eq!(env.get("ethaddr"), None);
    }

    #[test]
    fn set_keeps_every_other_line() {
        let mut env = UbootEnv::from_bytes(EXAMPLE.as_bytes());
        assert_eq!(
            env.get("v").as_deref(),
            Some("loglevel=4 usbhid.jspoll=1 xpad.cpoll=1")
        );
        assert!(env.set("ethaddr", "02:11:22:33:44:55").unwrap());
        assert_eq!(
            String::from_utf8(env.to_bytes()).unwrap(),
            "v=loglevel=4 usbhid.jspoll=1 xpad.cpoll=1\nethaddr=02:11:22:33:44:55\n"
        );
        assert!(!env.set("ethaddr", "02:11:22:33:44:55").unwrap());
        // every line naming it, indentation and line ending kept
        let mut env = UbootEnv::from_bytes(
            b"# keep\n ethaddr=02:00:00:00:00:01\r\nv=x\nethaddr\n#ethaddr=old",
        );
        env.set("ethaddr", "02:AA:BB:CC:DD:EE").unwrap();
        assert_eq!(
            String::from_utf8(env.to_bytes()).unwrap(),
            "# keep\n ethaddr=02:AA:BB:CC:DD:EE\r\nv=x\nethaddr=02:AA:BB:CC:DD:EE\n#ethaddr=old"
        );
        // no final newline: one is added before appending
        let mut env = UbootEnv::from_bytes(b"v=x");
        env.set("ethaddr", "02:00:00:00:00:09").unwrap();
        assert_eq!(env.to_bytes(), b"v=x\nethaddr=02:00:00:00:00:09\n");
        let mut env = UbootEnv::default();
        env.set("ethaddr", "02:00:00:00:00:09").unwrap();
        assert_eq!(env.to_bytes(), b"ethaddr=02:00:00:00:00:09\n");
        assert!(env.set("a=b", "1").is_err());
        assert!(env.set("#a", "1").is_err());
        assert!(env.set("a", "1\n").is_err());
        assert!(env.set("a", "").is_err());
    }

    fn fake(base: &Path) -> Roots {
        let r = Roots::under(base);
        std::fs::create_dir_all(r.media_fat.join("linux")).unwrap();
        let net = r.sys.join("class/net/eth0");
        std::fs::create_dir_all(&net).unwrap();
        std::fs::write(net.join("address"), "02:03:04:05:06:07\n").unwrap();
        r
    }

    #[test]
    fn status_and_write() {
        let t = tempfile::tempdir().unwrap();
        let r = fake(t.path());
        // no file: the default address, nothing pending
        let s = mac_status(&r).unwrap();
        assert_eq!(s.current, Some(DEFAULT_MAC));
        assert_eq!(s.configured, Some(DEFAULT_MAC));
        assert!(!s.set_in_file && !s.pending() && s.is_default());
        // the example file is kept, the address added
        std::fs::write(uboot_txt(&r), EXAMPLE).unwrap();
        let mac = Mac::parse("02:12:34:56:78:9A").unwrap();
        assert!(write_mac(&r, mac).unwrap());
        assert!(!write_mac(&r, mac).unwrap());
        assert_eq!(
            std::fs::read_to_string(uboot_txt(&r)).unwrap(),
            format!("{EXAMPLE}ethaddr=02:12:34:56:78:9A\n")
        );
        let s = mac_status(&r).unwrap();
        assert_eq!(s.configured, Some(mac));
        assert!(s.set_in_file && s.pending() && !s.is_default());
        // refused addresses leave the file alone
        assert!(write_mac(&r, Mac([0x01, 0, 0, 0, 0, 1])).is_err());
        assert!(write_mac(&r, Mac([0; 6])).is_err());
        // a broken value is reported as unknown
        std::fs::write(uboot_txt(&r), "ethaddr=nonsense\n").unwrap();
        assert_eq!(mac_status(&r).unwrap().configured, None);
        // the script's output (only ethaddr) is a valid file too
        std::fs::write(uboot_txt(&r), "ethaddr=00:12:34:56:78:9A\n").unwrap();
        let s = mac_status(&r).unwrap();
        assert!(!s.configured.unwrap().is_locally_administered());
        // created when missing (linux/ exists on every card)
        std::fs::remove_file(uboot_txt(&r)).unwrap();
        assert!(write_mac(&r, mac).unwrap());
        assert_eq!(
            std::fs::read_to_string(uboot_txt(&r)).unwrap(),
            "ethaddr=02:12:34:56:78:9A\n"
        );
        // no eth0
        std::fs::remove_dir_all(r.sys.join("class/net/eth0")).unwrap();
        let s = mac_status(&r).unwrap();
        assert_eq!(s.current, None);
        assert!(!s.pending());
    }
}
