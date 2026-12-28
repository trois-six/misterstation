//! A small zip writer: deflated members one after the other, without
//! ZIP64 (the archives MiSTerStation writes, a support file, are a few
//! hundred KB). Nothing is buffered but the member being compressed.

use std::io::{self, Write};

use super::{CENTRAL_SIGNATURE, EOCD_SIGNATURE, LOCAL_SIGNATURE};

/// `version needed to extract`: 2.0, deflate.
const VERSION: u16 = 20;
/// The names are UTF-8 (general purpose flag bit 11).
const UTF8_NAMES: u16 = 0x800;
const DEFLATED: u16 = 8;
/// 1980-01-01, the first date of a zip: the clock of a MiSTer without a
/// network is not to be trusted.
const DATE: u16 = 0x21;

/// Writes an archive to `out`.
pub struct Writer<W> {
    out: W,
    offset: u32,
    central: Vec<u8>,
    members: u16,
}

fn too_big() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "zip: too big")
}

fn len32(n: usize) -> io::Result<u32> {
    u32::try_from(n).map_err(|_| too_big())
}

impl<W: Write> Writer<W> {
    pub const fn new(out: W) -> Self {
        Self {
            out,
            offset: 0,
            central: Vec::new(),
            members: 0,
        }
    }

    /// Adds the member `name` (`/` between folders) holding `data`.
    ///
    /// # Errors
    ///
    /// `out` cannot be written, or the archive passes 4 GiB.
    pub fn add(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data)?;
        let body = encoder.finish()?;

        // what the local and the central headers share
        let mut fields = Vec::with_capacity(26);
        fields.extend_from_slice(&VERSION.to_le_bytes());
        fields.extend_from_slice(&UTF8_NAMES.to_le_bytes());
        fields.extend_from_slice(&DEFLATED.to_le_bytes());
        fields.extend_from_slice(&0u16.to_le_bytes());
        fields.extend_from_slice(&DATE.to_le_bytes());
        fields.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
        fields.extend_from_slice(&len32(body.len())?.to_le_bytes());
        fields.extend_from_slice(&len32(data.len())?.to_le_bytes());
        let name_len = u16::try_from(name.len()).map_err(|_| too_big())?;
        fields.extend_from_slice(&name_len.to_le_bytes());
        fields.extend_from_slice(&0u16.to_le_bytes());

        let header = LOCAL_SIGNATURE.to_le_bytes();
        let next = [header.len(), fields.len(), name.len(), body.len()]
            .into_iter()
            .try_fold(self.offset, |at, n| at.checked_add(len32(n).ok()?))
            .ok_or_else(too_big)?;
        let members = self.members.checked_add(1).ok_or_else(too_big)?;
        self.out.write_all(&header)?;
        self.out.write_all(&fields)?;
        self.out.write_all(name.as_bytes())?;
        self.out.write_all(&body)?;

        self.central
            .extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
        self.central.extend_from_slice(&VERSION.to_le_bytes());
        self.central.extend_from_slice(&fields);
        // comment, disk, internal and external attributes: none
        self.central.extend_from_slice(&[0; 10]);
        self.central.extend_from_slice(&self.offset.to_le_bytes());
        self.central.extend_from_slice(name.as_bytes());
        self.offset = next;
        self.members = members;
        Ok(())
    }

    /// Writes the central directory and gives `out` back.
    ///
    /// # Errors
    ///
    /// `out` cannot be written.
    pub fn finish(mut self) -> io::Result<W> {
        let size = len32(self.central.len())?;
        self.out.write_all(&self.central)?;
        self.out.write_all(&EOCD_SIGNATURE.to_le_bytes())?;
        self.out.write_all(&[0; 4])?;
        self.out.write_all(&self.members.to_le_bytes())?;
        self.out.write_all(&self.members.to_le_bytes())?;
        self.out.write_all(&size.to_le_bytes())?;
        self.out.write_all(&self.offset.to_le_bytes())?;
        self.out.write_all(&0u16.to_le_bytes())?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::super::{Archive, Options};
    use super::*;

    #[test]
    fn an_archive_reads_back() {
        let mut w = Writer::new(Vec::new());
        let big = b"0123456789".repeat(10_000);
        w.add("log.txt", &big).unwrap();
        w.add("é/empty.txt", b"").unwrap();
        let data = w.finish().unwrap();
        assert!(data.len() < 2_000);

        let mut a = Archive::open(Cursor::new(data), Options::PYTHON).unwrap();
        let log = a.find("log.txt").unwrap();
        assert_eq!(a.read_to_vec(log, 1 << 20).unwrap(), big);
        let empty = a.find("é/empty.txt").unwrap();
        assert!(a.read_to_vec(empty, 10).unwrap().is_empty());
    }

    #[test]
    fn an_empty_archive_is_valid() {
        let data = Writer::new(Vec::new()).finish().unwrap();
        let a = Archive::open(Cursor::new(data), Options::PYTHON).unwrap();
        assert_eq!(a.total_size(), 0);
    }
}
