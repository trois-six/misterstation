//! C string helpers for the ALSA backends' kernel structures (the
//! structures and requests themselves are in `core::sys::alsa`).

/// Copies `s` into a fixed, NUL-padded C char array (truncated to fit).
pub(crate) fn copy_name(dst: &mut [u8], s: &str) {
    dst.fill(0);
    let n = s.len().min(dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
}

/// The NUL-terminated string in a C char array.
pub(crate) fn c_str(b: &[u8]) -> &str {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    std::str::from_utf8(&b[..end]).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        let mut b = [0xffu8; 8];
        copy_name(&mut b, "Master Playback");
        assert_eq!(c_str(&b), "Master ");
        copy_name(&mut b, "PCM");
        assert_eq!(&b, b"PCM\0\0\0\0\0");
    }
}
