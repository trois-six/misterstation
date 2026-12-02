//! Elements shown by the hardware sprite layer of MiSTerStation's menu
//! core (ABI 1.6, stage C of the FPGA layered composition; MiSTerStation,
//! not in ES).

use crate::app::mister::compositor::abi::SpriteFormat;

/// A sprite's source, as the core reads it ([`super::Surface::upload_sprite_source`]):
/// `height` rows of `width` pixels, each row `stride` bytes (a multiple of
/// 8) from the last.
pub struct SpriteSource {
    /// The source's number (each source made gets a new one).
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// [`SpriteFormat::PPal8`] (indices into `palette`) or
    /// [`SpriteFormat::Argb4444`].
    pub format: SpriteFormat,
    /// `height * stride` bytes.
    pub bytes: Vec<u8>,
    /// The palette of a palettized source: 256 premultiplied
    /// `0xAARRGGBB` entries.
    pub palette: Option<Box<[u32; 256]>>,
}
