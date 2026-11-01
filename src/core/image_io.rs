//! Port of `es-core/src/ImageIO.{h,cpp}`.
//!
//! ES decodes with FreeImage, whose scanline 0 is the **bottom** row of the
//! image, and copies the scanlines in that order: the RGBA buffer it returns
//! is bottom-up. ES's texture coordinates (`ImageComponent` samples `v = 1`
//! at the top of the quad) rely on that, so [`load_from_memory_rgba32`]
//! returns the same bottom-up rows.
//!
//! Decoding uses the `image` crate: PNG, JPEG, GIF (first frame), BMP, WebP,
//! TGA and ICO, the FreeImage formats themes and scraped media use.

use image::{ImageError, ImageFormat, ImageReader, Limits};

/// The most memory one decoded image may take, in bytes (decoder buffer
/// and RGBA result alike).
///
/// ES bug fixed: FreeImage decodes any size, and a large image (a
/// 10000x10000 scan is 400 MB of RGBA) exhausts the memory of a small
/// board, where the kernel's OOM killer may pick Main_MiSTer or ES. Larger
/// images fail to load like corrupt ones. 128 MiB (a 5800x5800 RGBA image)
/// on 32-bit targets such as the DE10-Nano, the `image` crate's default
/// 512 MiB elsewhere.
#[cfg(target_pointer_width = "32")]
pub const MAX_IMAGE_BYTES: u64 = 128 << 20;
#[cfg(not(target_pointer_width = "32"))]
pub const MAX_IMAGE_BYTES: u64 = 512 << 20;

/// `ImageIO::loadFromMemoryRGBA32`: decodes `data` into straight-alpha RGBA
/// bytes, rows bottom-up (FreeImage order). Returns the pixels, the width
/// and the height; an empty vector (and `0 x 0`) on failure.
pub fn load_from_memory_rgba32(data: &[u8]) -> (Vec<u8>, usize, usize) {
    //detect the filetype from data
    let format = match image::guess_format(data) {
        Ok(format) => Some(format),
        // TGA has no magic number; FreeImage recognizes it from its header.
        Err(_) if looks_like_tga(data) => Some(ImageFormat::Tga),
        Err(_) => None,
    };
    let Some(format) = format else {
        log::error!("Error - File type unknown!");
        return (Vec::new(), 0, 0);
    };

    //file type is supported. load image
    let mut reader = ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_BYTES);
    reader.limits(limits);
    let image = match reader.decode() {
        Ok(image) if u64::from(image.width()) * u64::from(image.height()) * 4 > MAX_IMAGE_BYTES => {
            log::error!("Error - Failed to load image from memory!");
            return (Vec::new(), 0, 0);
        }
        Ok(image) => image,
        Err(ImageError::Unsupported(_)) => {
            log::error!("Error - File type unsupported!");
            return (Vec::new(), 0, 0);
        }
        Err(_) => {
            log::error!("Error - Failed to load image from memory!");
            return (Vec::new(), 0, 0);
        }
    };

    //loaded. convert to 32bit if necessary (no copy when it already is)
    let rgba = image.into_rgba8();
    let width = rgba.width() as usize;
    let height = rgba.height() as usize;
    let mut raw_data = rgba.into_raw();

    // FreeImage scanlines are bottom-up: reproduce its row order in place.
    flip_pixels_vert(&mut raw_data, width, height);

    (raw_data, width, height)
}

/// FreeImage's TGA validation: a known image type, color map type and pixel
/// depth in the 18 byte header.
fn looks_like_tga(data: &[u8]) -> bool {
    if data.len() < 18 {
        return false;
    }
    let color_map_type = data[1];
    let image_type = data[2];
    let depth = data[16];
    matches!(color_map_type, 0 | 1)
        && matches!(image_type, 1 | 2 | 3 | 9 | 10 | 11)
        && matches!(depth, 8 | 15 | 16 | 24 | 32)
}

/// `ImageIO::flipPixelsVert`: swaps rows `y` and `height - 1 - y` of a
/// 4 bytes per pixel buffer.
pub fn flip_pixels_vert(image_px: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    if stride == 0 || image_px.len() < stride * height {
        return;
    }
    for y in 0..height / 2 {
        let (top, bottom) = image_px.split_at_mut((height - 1 - y) * stride);
        top[y * stride..(y + 1) * stride].swap_with_slice(&mut bottom[..stride]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x3 PNG whose rows are red, green, blue from top to bottom; the
    /// right column is half transparent.
    fn png_2x3() -> Vec<u8> {
        let mut img = image::RgbaImage::new(2, 3);
        let rows = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
        for (y, c) in rows.iter().enumerate() {
            img.put_pixel(0, y as u32, image::Rgba([c[0], c[1], c[2], 255]));
            img.put_pixel(1, y as u32, image::Rgba([c[0], c[1], c[2], 128]));
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn rows_come_out_bottom_up_like_freeimage() {
        let (px, w, h) = load_from_memory_rgba32(&png_2x3());
        assert_eq!((w, h), (2, 3));
        assert_eq!(px.len(), 2 * 3 * 4);
        // Row 0 is the bottom (blue) row, row 2 the top (red) row.
        assert_eq!(&px[0..8], &[0, 0, 255, 255, 0, 0, 255, 128]);
        assert_eq!(&px[8..16], &[0, 255, 0, 255, 0, 255, 0, 128]);
        assert_eq!(&px[16..24], &[255, 0, 0, 255, 255, 0, 0, 128]);
    }

    #[test]
    fn palette_and_grey_images_become_rgba() {
        let img = image::GrayImage::from_raw(1, 2, vec![10, 200]).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        let (px, w, h) = load_from_memory_rgba32(&out.into_inner());
        assert_eq!((w, h), (1, 2));
        assert_eq!(px, vec![200, 200, 200, 255, 10, 10, 10, 255]);
    }

    #[test]
    fn tga_without_magic_is_recognized() {
        let img = image::RgbaImage::from_raw(1, 2, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Tga).unwrap();
        let (px, w, h) = load_from_memory_rgba32(&out.into_inner());
        assert_eq!((w, h), (1, 2));
        assert_eq!(px, vec![5, 6, 7, 8, 1, 2, 3, 4]);
    }

    #[test]
    fn unknown_and_corrupt_data_give_nothing() {
        assert_eq!(load_from_memory_rgba32(b"not an image"), (Vec::new(), 0, 0));
        assert_eq!(load_from_memory_rgba32(&[]), (Vec::new(), 0, 0));
        let mut png = png_2x3();
        png.truncate(40);
        assert_eq!(load_from_memory_rgba32(&png), (Vec::new(), 0, 0));
    }

    /// zlib's CRC-32 (PNG chunks).
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn images_above_the_memory_limit_are_rejected() {
        // ES bug fixed: a 30000x30000 PNG (3.6 GB of RGBA) is not
        // allocated; its header is patched, its data is a 2x3 image's
        let mut png = png_2x3();
        png[16..20].copy_from_slice(&30000u32.to_be_bytes());
        png[20..24].copy_from_slice(&30000u32.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(load_from_memory_rgba32(&png), (Vec::new(), 0, 0));
    }

    #[test]
    fn flip_swaps_rows() {
        let mut px: Vec<u8> = (0..24).collect();
        flip_pixels_vert(&mut px, 2, 3);
        let expected: Vec<u8> = (16..24).chain(8..16).chain(0..8).collect();
        assert_eq!(px, expected);
        // Odd middle row stays; a single row is unchanged.
        let mut one: Vec<u8> = (0..8).collect();
        flip_pixels_vert(&mut one, 2, 1);
        assert_eq!(one, (0..8).collect::<Vec<u8>>());
    }
}
