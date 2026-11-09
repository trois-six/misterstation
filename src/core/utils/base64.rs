//! Standard base64 (RFC 4648), not an ES file: HTTP Basic authentication
//! (`httplib`'s `base64_encode`, with padding) and OpenSSH's fingerprints
//! (without).

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `data` in base64, `=`-padded to a multiple of 4 characters when `pad`.
pub fn encode(data: &[u8], pad: bool) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes of base64 `text`, padding optional; `None` on any other
/// character.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = ALPHABET.iter().position(|&x| x == c)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padded_and_unpadded() {
        assert_eq!(encode(b"", true), "");
        assert_eq!(encode(b"f", true), "Zg==");
        assert_eq!(encode(b"fo", true), "Zm8=");
        assert_eq!(encode(b"foo", true), "Zm9v");
        assert_eq!(encode(b"user:p@ss", true), "dXNlcjpwQHNz");
        assert_eq!(encode(b"f", false), "Zg");
        assert_eq!(encode(b"fo", false), "Zm8");
    }

    #[test]
    fn round_trips() {
        for len in 0..40 {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(decode(&encode(&data, false)).unwrap(), data);
            assert_eq!(decode(&encode(&data, true)).unwrap(), data);
        }
        assert_eq!(decode("Zm9v!"), None);
    }
}
