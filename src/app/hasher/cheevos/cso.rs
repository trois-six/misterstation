//! Compressed ISO images (`.cso`, the CISO format of PSP and PlayStation 2
//! emulators), read as the ISO they compress so they hash as the `.iso`
//! (as PPSSPP's and PCSX2's own RetroAchievements readers do; rcheevos'
//! reader only reads plain files).
//!
//! The 24-byte header (`CISO`, header size, uncompressed size (64-bit),
//! block size, version, index alignment) is followed by one 32-bit index
//! entry per block plus one: the block's offset shifted right by the
//! alignment, bit 31 set for a stored block; the others are raw Deflate
//! streams. Version 2 (LZ4 blocks) is not supported.
//!
//! # Cost
//!
//! Read only while a `.cso` image is hashed: two index entries and one
//! block per block read (no index table in memory), one decompressed
//! block (2 KB usually) kept.

use std::io::Read;

use super::{FileSource, Source};

/// The header's size.
const HEADER_SIZE: u64 = 0x18;
/// The largest block size accepted.
const MAX_BLOCK_SIZE: u32 = 1024 * 1024;

/// A CISO image, read as the ISO it compresses.
pub(super) struct CsoSource {
    file: FileSource,
    len: u64,
    block_size: u32,
    align: u8,
    /// The decompressed block `block_num`.
    block: Vec<u8>,
    block_num: Option<u64>,
    compressed: Vec<u8>,
}

impl CsoSource {
    /// Opens the CISO image at `path`; `None` (logged) when it is not one.
    pub(super) fn open(path: &str) -> Option<Self> {
        let mut file = FileSource::open(path)?;
        let mut header = [0u8; HEADER_SIZE as usize];
        if file.read_at(0, &mut header) != header.len() || &header[..4] != b"CISO" {
            log::warn!("cheevos -> not a CISO image ({path})");
            return None;
        }
        let len = u64::from_le_bytes(header[8..16].try_into().ok()?);
        let block_size = u32::from_le_bytes(header[16..20].try_into().ok()?);
        let version = header[20];
        let align = header[21];
        if version > 1 || block_size == 0 || block_size > MAX_BLOCK_SIZE || align > 31 {
            log::warn!("cheevos -> unsupported CISO image (version {version}) ({path})");
            return None;
        }
        Some(Self {
            file,
            len,
            block_size,
            align,
            block: vec![0; block_size as usize],
            block_num: None,
            compressed: Vec::new(),
        })
    }

    /// Decompresses block `num` into [`Self::block`].
    fn load(&mut self, num: u64) -> bool {
        if self.block_num == Some(num) {
            return true;
        }
        self.block_num = None;
        let mut index = [0u8; 8];
        if self.file.read_at(HEADER_SIZE + num * 4, &mut index) != index.len() {
            return false;
        }
        let entry = u32::from_le_bytes([index[0], index[1], index[2], index[3]]);
        let next = u32::from_le_bytes([index[4], index[5], index[6], index[7]]);
        let start = u64::from(entry & 0x7FFF_FFFF) << self.align;
        let end = u64::from(next & 0x7FFF_FFFF) << self.align;
        let block_size = self.block_size as usize;
        if entry & 0x8000_0000 != 0 {
            // stored
            let n = self.file.read_at(start, &mut self.block);
            self.block[n..].fill(0);
        } else {
            let Some(size) = end
                .checked_sub(start)
                .and_then(|s| usize::try_from(s).ok())
                .filter(|&s| s <= block_size * 2 + 64)
            else {
                return false;
            };
            self.compressed.resize(size, 0);
            let n = self.file.read_at(start, &mut self.compressed);
            let mut inflater = flate2::read::DeflateDecoder::new(&self.compressed[..n]);
            let mut done = 0;
            while done < block_size {
                match inflater.read(&mut self.block[done..]) {
                    Ok(0) => break,
                    Ok(read) => done += read,
                    Err(_) => return false,
                }
            }
            self.block[done..].fill(0);
        }
        self.block_num = Some(num);
        true
    }
}

impl Source for CsoSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> usize {
        if offset >= self.len {
            return 0;
        }
        let want = usize::try_from((self.len - offset).min(buf.len() as u64)).unwrap_or(buf.len());
        let block_size = u64::from(self.block_size);
        let mut done = 0;
        while done < want {
            let pos = offset + done as u64;
            let in_block = (pos % block_size) as usize;
            if !self.load(pos / block_size) {
                break;
            }
            let n = (self.block_size as usize - in_block).min(want - done);
            buf[done..done + n].copy_from_slice(&self.block[in_block..in_block + n]);
            done += n;
        }
        done
    }
}
