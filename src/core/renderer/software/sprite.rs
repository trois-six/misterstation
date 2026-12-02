//! Elements shown by the hardware sprite layer of MiSTerStation's menu
//! core (ABI 1.6, stage C of the FPGA layered composition; MiSTerStation,
//! not in ES): their sources.
//!
//! An element is drawn once, at the largest scale it takes, over
//! transparent black, keeping each pixel's alpha (premultiplied, as the
//! frames over a page); its transparent margins are cut (one transparent
//! pixel kept around it, so that the core's bilinear sampling fades its
//! edges as the drawing did), and its pixels go to one of the core's
//! formats ([`quantize`]): 256 premultiplied colours, or ARGB4444. The
//! rows are packed with a stride rounded up to 8 bytes, as the core's row
//! cache and its bursts want them.

mod quantize;

pub use quantize::{Quantized, quantize};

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

/// The part of a `w` x `h` picture (premultiplied `0xAARRGGBB`) that is
/// not transparent, with a transparent pixel around it where the picture
/// has one: its corner and size, `None` when every pixel is transparent.
#[must_use]
pub fn opaque_bounds(px: &[u32], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for y in 0..h {
        let row = &px[y * w..(y + 1) * w];
        let Some(x0) = row.iter().position(|&p| p >> 24 != 0) else {
            continue;
        };
        let x1 = row.iter().rposition(|&p| p >> 24 != 0).unwrap_or(x0) + 1;
        b = Some(match b {
            None => (x0, y, x1, y + 1),
            Some((a0, b0, a1, _)) => (a0.min(x0), b0, a1.max(x1), y + 1),
        });
    }
    let (x0, y0, x1, y1) = b?;
    let (x0, y0) = (x0.saturating_sub(1), y0.saturating_sub(1));
    let (x1, y1) = ((x1 + 1).min(w), (y1 + 1).min(h));
    Some((x0, y0, x1 - x0, y1 - y0))
}

/// Source `id` made of a `w` x `h` picture drawn over transparent black
/// (premultiplied `0xAARRGGBB`): its opaque part ([`opaque_bounds`]) in
/// the core's format; with the corner of that part in the picture.
/// `None` when nothing in it is drawn.
#[must_use]
pub fn make_source(id: u64, px: &[u32], w: usize, h: usize) -> Option<(SpriteSource, (u32, u32))> {
    let (x0, y0, cw, ch) = opaque_bounds(px, w, h)?;
    let mut part = Vec::with_capacity(cw * ch);
    for y in y0..y0 + ch {
        part.extend_from_slice(&px[y * w + x0..y * w + x0 + cw]);
    }
    let q = quantize(&part, cw, ch);
    let (format, bpp) = match &q {
        Quantized::Pal8 { .. } => (SpriteFormat::PPal8, 1),
        Quantized::Argb4444(_) => (SpriteFormat::Argb4444, 2),
    };
    let stride = (cw * bpp).next_multiple_of(8);
    let mut bytes = vec![0u8; stride * ch];
    let palette = match q {
        Quantized::Pal8 { indices, palette } => {
            for (row, src) in bytes.chunks_exact_mut(stride).zip(indices.chunks_exact(cw)) {
                row[..cw].copy_from_slice(src);
            }
            Some(palette)
        }
        Quantized::Argb4444(pixels) => {
            for (row, src) in bytes.chunks_exact_mut(stride).zip(pixels.chunks_exact(cw)) {
                row[..2 * cw].copy_from_slice(bytemuck::cast_slice(src));
            }
            None
        }
    };
    let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
    Some((
        SpriteSource {
            id,
            width: n(cw),
            height: n(ch),
            stride: n(stride),
            format,
            bytes,
            palette,
        },
        (n(x0), n(y0)),
    ))
}

#[cfg(test)]
mod tests;
