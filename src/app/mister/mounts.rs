//! `mister::mounts`: not an ES file (platform layer).
//!
//! `/proc/self/mounts`, as the storage menu, the game drives and the
//! system information read it.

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

/// Whether `entries[index]` is the visible mount of its mount point: no
/// later entry mounts something over it.
pub fn is_visible(entries: &[MountEntry], index: usize) -> bool {
    let point = &entries[index].mount_point;
    !entries[index + 1..].iter().any(|m| m.mount_point == *point)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_visibility() {
        let m = parse_mounts(
            "/dev/sda1 /media/usb0 exfat rw 0 0\n//nas/a\\040b /media/fat/cifs cifs rw 0 0\n/dev/sdb1 /media/usb0 vfat rw 0 0\n",
        );
        assert_eq!(m[1].source, "//nas/a b");
        assert!(!is_visible(&m, 0));
        assert!(is_visible(&m, 1));
        assert!(is_visible(&m, 2));
    }
}
