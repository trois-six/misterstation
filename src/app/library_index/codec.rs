//! The library index's encoding: little-endian integers, LEB128 numbers,
//! strings as their length then their UTF-8 bytes. Reading never panics:
//! every read is bounds-checked and a string is validated as UTF-8, so a
//! damaged file gives `None`.

/// Appends encoded values to a buffer.
#[derive(Debug, Default)]
pub(crate) struct Writer {
    pub(crate) buf: Vec<u8>,
}

impl Writer {
    pub(crate) fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    /// A LEB128 number.
    pub(crate) fn num(&mut self, mut v: u64) {
        loop {
            let byte = v.to_le_bytes()[0] & 0x7F;
            v >>= 7;
            if v == 0 {
                self.buf.push(byte);
                return;
            }
            self.buf.push(byte | 0x80);
        }
    }

    /// A signed number (zigzag LEB128).
    pub(crate) fn signed(&mut self, v: i64) {
        self.num(((v << 1) ^ (v >> 63)).cast_unsigned());
    }

    pub(crate) fn bytes(&mut self, v: &[u8]) {
        self.num(v.len() as u64);
        self.buf.extend_from_slice(v);
    }

    pub(crate) fn str(&mut self, v: &str) {
        self.bytes(v.as_bytes());
    }
}

/// Reads encoded values from a buffer.
#[derive(Debug, Clone)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    /// Whether everything was read.
    pub(crate) fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        let (&first, rest) = self.data.split_first()?;
        self.data = rest;
        Some(first)
    }

    /// A LEB128 number (at most ten bytes).
    pub(crate) fn num(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            v |= u64::from(byte & 0x7F).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// A number that must fit `usize` (a count or a length).
    pub(crate) fn len(&mut self) -> Option<usize> {
        usize::try_from(self.num()?).ok()
    }

    /// A number that must fit `u32`.
    pub(crate) fn u32(&mut self) -> Option<u32> {
        u32::try_from(self.num()?).ok()
    }

    pub(crate) fn signed(&mut self) -> Option<i64> {
        let v = self.num()?;
        Some((v >> 1).cast_signed() ^ (v & 1).cast_signed().wrapping_neg())
    }

    pub(crate) fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.len()?;
        if len > self.data.len() {
            return None;
        }
        let (bytes, rest) = self.data.split_at(len);
        self.data = rest;
        Some(bytes)
    }

    pub(crate) fn str(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    pub(crate) fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_damage() {
        let mut w = Writer::default();
        w.u8(7);
        for v in [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX] {
            w.num(v);
        }
        for v in [0, -1, 1, i64::MIN, i64::MAX] {
            w.signed(v);
        }
        w.str("é/x");
        w.u8(1);
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.u8(), Some(7));
        for v in [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX] {
            assert_eq!(r.num(), Some(v));
        }
        for v in [0, -1, 1, i64::MIN, i64::MAX] {
            assert_eq!(r.signed(), Some(v));
        }
        assert_eq!(r.str(), Some("é/x"));
        assert_eq!(r.bool(), Some(true));
        assert!(r.is_empty());
        assert_eq!(r.u8(), None);

        // truncated, too long, invalid UTF-8, an endless number
        assert_eq!(Reader::new(&[5, b'a']).str(), None);
        assert_eq!(Reader::new(&[2, 0xC3, 0x28]).str(), None);
        assert_eq!(Reader::new(&[0xFF; 11]).num(), None);
        assert_eq!(Reader::new(&[0x80]).num(), None);
        assert_eq!(Reader::new(&[2]).bool(), None);
        assert_eq!(
            Reader::new(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]).u32(),
            Some(u32::MAX)
        );
        assert_eq!(Reader::new(&[0x80, 0x80, 0x80, 0x80, 0x10]).u32(), None);
    }
}
