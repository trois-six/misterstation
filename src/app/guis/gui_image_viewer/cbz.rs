//! The CBZ part of Batocera's image viewer (`loadCbz`, J2): the pages of
//! a zip archive of images, read from the archive one at a time.
//!
//! Lean: Batocera extracts every page to a temporary folder (`/tmp`, which
//! is RAM on a MiSTer) on a thread pool; here a page is read from the
//! archive into memory when it is shown, decoded, and the compressed bytes
//! dropped. Only the central directory is kept while the viewer is open.
//! The archive is read by the shared zip reader (`core::utils::zip`).

use std::fs::File;
use std::io;

use crate::core::utils::zip::{self, Options};

/// The largest page read (compressed or not): larger entries are skipped
/// like corrupt ones.
pub const MAX_PAGE_BYTES: u64 = 64 * 1024 * 1024;

/// The image types a page may be.
///
/// Batocera bug fixed: Batocera kept the `.jpg` entries only, so the PNG,
/// JPEG-named and WebP pages most comic archives also hold were missing.
const PAGE_EXTENSIONS: [&str; 6] = [".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp"];

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid zip archive")
}

/// An open CBZ archive: its pages (indexes of archive entries), in
/// reading order.
pub struct Archive {
    zip: zip::Archive<File>,
    pages: Vec<usize>,
}

impl Archive {
    /// Opens `path` and lists its pages (`loadCbz`): image entries not
    /// starting with `__` (`__MACOSX`), sorted by name without case.
    pub fn open(path: &str) -> io::Result<Self> {
        let zip = zip::Archive::open(File::open(path)?, Options::MINIZ)?;
        let mut pages: Vec<usize> = zip
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let lower = e.name.to_lowercase();
                !e.name.starts_with("__")
                    && !lower.ends_with('/')
                    && PAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
            })
            .map(|(i, _)| i)
            .collect();
        pages.sort_by_cached_key(|&i| zip.entries[i].name.to_lowercase());
        Ok(Self { zip, pages })
    }

    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The page names (tests).
    #[cfg(test)]
    pub fn page_names(&self) -> Vec<&str> {
        self.pages
            .iter()
            .map(|&i| self.zip.entries[i].name.as_str())
            .collect()
    }

    /// The content of page `index` (stored or deflated, checked against
    /// its CRC and size; a page larger than [`MAX_PAGE_BYTES`] is an
    /// error).
    pub fn read_page(&mut self, index: usize) -> io::Result<Vec<u8>> {
        let &entry = self.pages.get(index).ok_or_else(invalid)?;
        self.zip.read_to_vec(entry, MAX_PAGE_BYTES)
    }
}
