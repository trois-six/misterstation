//! The CBZ part of Batocera's image viewer (`loadCbz`, J2): the pages of
//! a zip archive of images, read from the archive one at a time.
//!
//! Lean: Batocera extracts every page to a temporary folder (`/tmp`, which
//! is RAM on a MiSTer) on a thread pool; here a page is read from the
//! archive into memory when it is shown, decoded, and the compressed bytes
//! dropped. Only the central directory is kept while the viewer is open.
//! The archive is read by the hasher's zip reader (`hasher::zip`).

use std::io;

use crate::app::hasher::zip::{Entry, Zip};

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

/// An open CBZ archive: its pages (name and entry), in reading order.
pub struct Archive {
    zip: Zip,
    pages: Vec<(String, Entry)>,
}

impl Archive {
    /// Opens `path` and lists its pages (`loadCbz`): image entries not
    /// starting with `__` (`__MACOSX`), sorted by name without case.
    pub fn open(path: &str) -> io::Result<Self> {
        let mut zip = Zip::open(path)?;
        let mut pages: Vec<(String, Entry)> = zip
            .entries()?
            .into_iter()
            .map(|e| (String::from_utf8_lossy(&e.name).into_owned(), e))
            .filter(|(name, _)| {
                let lower = name.to_lowercase();
                !name.starts_with("__")
                    && !lower.ends_with('/')
                    && PAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
            })
            .collect();
        pages.sort_by_cached_key(|(name, _)| name.to_lowercase());
        Ok(Self { zip, pages })
    }

    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The page names (tests).
    pub fn page_names(&self) -> Vec<&str> {
        self.pages.iter().map(|(name, _)| name.as_str()).collect()
    }

    /// The content of page `index` (stored or deflated, checked against
    /// its CRC and size; a page larger than [`MAX_PAGE_BYTES`] is an
    /// error).
    pub fn read_page(&mut self, index: usize) -> io::Result<Vec<u8>> {
        let (_, entry) = self.pages.get(index).ok_or_else(invalid)?;
        if entry.size > MAX_PAGE_BYTES {
            return Err(invalid());
        }
        let mut out = Vec::with_capacity(entry.size as usize);
        self.zip
            .read_entry(entry, |chunk| out.extend_from_slice(chunk))?;
        Ok(out)
    }
}
