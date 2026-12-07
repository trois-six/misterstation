//! The pictures uploaded ahead and the pair of layers (ABI 1.7) against a
//! sparse file standing in for `/dev/mem`.

use std::io::{Read, Seek, SeekFrom};

use super::super::tests::{detect, get, put, table};
use super::super::{UiPages, install};
use super::*;
use crate::app::mister::compositor::video::Display;
use crate::core::renderer::{Rect, Texture, TextureType};

/// A sparse `/dev/mem` reaching the pictures' slots.
fn dev_mem() -> (tempfile::NamedTempFile, std::fs::File) {
    let f = tempfile::NamedTempFile::new().unwrap();
    f.as_file()
        .set_len(u64::from(PICTURES_ADDR) + SLOTS as u64 * u64::from(SLOT_BYTES))
        .unwrap();
    let file = f.reopen().unwrap();
    (f, file)
}

/// A status block of a core of ABI 1.`minor`, its DDR3 cleared.
fn status(frame: u32, applied: u32, minor: u32) -> [u32; 8] {
    [
        abi::STAT_MAGIC,
        0x0001_0000 | minor,
        frame,
        applied,
        0x27 | abi::ST_DDR3_CLEARED,
        0,
        0x0438_0780,
        0x021C_03C0,
    ]
}

/// The core of ABI 1.`minor` installed with two UI pages on a 960x540
/// framebuffer shown 2x on a 1080p output.
fn core(path: &std::path::Path, file: &mut std::fs::File, minor: u32) {
    put(file, abi::STAT_ADDR, &status(1, 0, minor));
    let c = detect(path, file, true).unwrap();
    put(file, abi::STAT_ADDR, &status(2, 0, minor));
    {
        let mut st = lock(&c.state);
        st.video.display = Some(Display {
            fb_width: 960,
            fb_height: 540,
            offset_x: 0,
            offset_y: 0,
            rotate: 0,
            alpha: true,
        });
        st.pages = Some(UiPages {
            base: 0x2200_1000,
            page_bytes: 960 * 540 * 4,
            stride: 960 * 4,
        });
    }
    install(c);
}

/// A small coordinate as a byte.
fn byte(v: u32) -> u8 {
    u8::try_from(v).unwrap()
}

/// A PNG of `width` x `height` pixels `color(x, y)` (`[r, g, b]`),
/// opaque, in `dir`.
fn png(
    dir: &std::path::Path,
    name: &str,
    width: u32,
    height: u32,
    color: impl Fn(u32, u32) -> [u8; 3],
) -> String {
    let path = dir.join(name);
    let img = image::RgbaImage::from_fn(width, height, |x, y| {
        let [red, green, blue] = color(x, y);
        image::Rgba([red, green, blue, 255])
    });
    img.save(&path).unwrap();
    path.to_str().unwrap().to_owned()
}

/// The texture a file's decode makes (rows bottom first, as ES loads an
/// image), named by its path.
fn texture_of(path: &str) -> TextureRef {
    let data = std::fs::read(path).unwrap();
    let (rgba, w, h) = crate::core::image_io::load_from_memory_rgba32(&data);
    let t = Texture::new(
        TextureType::Rgba,
        true,
        false,
        u32::try_from(w).unwrap(),
        u32::try_from(h).unwrap(),
        Some(&rgba),
    );
    t.set_source(picture_source(path));
    t
}

fn quad(texture: &TextureRef, alpha: u8, x: f32) -> BackgroundQuad<'_> {
    BackgroundQuad {
        texture,
        flipped: true,
        rect: [x, 0.0, x + 960.0, 540.0],
        tex: [0.0, 0.0, 1.0, 1.0],
        clip: Rect::new(0, 0, 960, 540),
        alpha,
        tint: 0xFF_FFFF,
        tile: None,
        stack: None,
    }
}

/// Frames at rest drawing `t` as their bottom image, enough to settle.
fn rest(t: &TextureRef) {
    for _ in 0..REST_FRAMES {
        picture_at_rest(Some(&quad(t, 255, 0.0)));
    }
}

fn hint(path: &str) -> PictureHint {
    PictureHint {
        path: path.to_owned(),
        tint: 0xFF_FFFF,
        flipped: true,
    }
}

/// Waits for the upload thread to end, its reports taken in (a minute at
/// most: the tests run under qemu, in parallel with the others).
fn settle() -> usize {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        let c = current().unwrap();
        let mut st = lock(&c.state);
        st.pics.reap();
        if st.pics.worker.is_none() {
            return st.pics.count();
        }
        drop(st);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the upload thread did not end");
}

fn bytes(file: &mut std::fs::File, addr: u32, n: usize) -> Vec<u8> {
    file.seek(SeekFrom::Start(u64::from(addr))).unwrap();
    let mut b = vec![0u8; n];
    file.read_exact(&mut b).unwrap();
    b
}

#[test]
fn named_pictures_upload_only_once_a_frame_at_rest_draws_one() {
    let dir = tempfile::tempdir().unwrap();
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, abi::MINOR_LAYER2);
    assert!(pictures_possible());
    let pa = png(dir.path(), "a.png", 6, 4, |x, y| {
        [10 * byte(x), 20 * byte(y), 7]
    });
    let pb = png(dir.path(), "b.png", 6, 4, |x, _| [200, byte(x), 99]);
    name_pictures(&[hint(&pa), hint(&pb)]);
    // nothing until a frame at rest draws one of them
    assert_eq!(settle(), 0);
    let other = texture_of(&png(dir.path(), "c.png", 3, 3, |_, _| [1, 2, 3]));
    picture_at_rest(Some(&quad(&other, 255, 0.0)));
    assert_eq!(settle(), 0, "an image the view did not name");
    let ta = texture_of(&pa);
    // (a frame at rest drawn after the naming)
    picture_at_rest(Some(&quad(&ta, 255, 0.0)));
    assert_eq!(settle(), 2, "both named pictures uploaded");
    // the slot holds the picture top row first, XRGB8888 little-endian
    let comp = current().unwrap();
    let st = lock(&comp.state);
    let slot = st
        .pics
        .find(&key_of(&quad(&ta, 255, 0.0)).unwrap())
        .expect("a's slot");
    drop(st);
    // (rows of 6 pixels: 32 bytes, 16-byte aligned)
    let px = bytes(&mut file, slot_base(slot), 32 * 4);
    for y in 0..4u32 {
        for x in 0..6u32 {
            let texel = &px[usize::try_from(y * 32 + x * 4).unwrap()..][..4];
            assert_eq!(texel, [7, 20 * byte(y), 10 * byte(x), 255], "({x}, {y})");
        }
    }
    // named again: nothing uploaded twice
    name_pictures(&[]);
    name_pictures(&[hint(&pb), hint(&pa)]);
    rest(&ta);
    assert_eq!(settle(), 2);
    super::super::release();
}

#[test]
fn a_pair_shows_in_the_background_layer_and_layer_2() {
    let dir = tempfile::tempdir().unwrap();
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, abi::MINOR_LAYER2);
    let pa = png(dir.path(), "a.png", 64, 36, |x, y| [byte(x), byte(y), 1]);
    let pb = png(dir.path(), "b.png", 64, 36, |x, y| [byte(y), byte(x), 2]);
    let (ta, tb) = (texture_of(&pa), texture_of(&pb));
    // not uploaded: the frame keeps them
    assert!(!show_pair(&quad(&ta, 0x77, 0.0), &quad(&tb, 0x87, 12.0)));
    name_pictures(&[hint(&pa), hint(&pb)]);
    rest(&ta);
    assert_eq!(settle(), 2);
    assert!(show_pair(&quad(&ta, 0x77, 0.0), &quad(&tb, 0x87, 12.0)));
    super::super::frame_end();
    let (desc, words) = table(&mut file);
    assert_ne!(words[abi::OFF_FLAGS / 4] & abi::FLAG_LAYER2, 0);
    assert_eq!(desc.ui.fmt, RgbFormat::Pargb8888);
    let l2w: [u32; abi::L2_WORDS] = get(&mut file, abi::L2_ADDR, abi::L2_WORDS)
        .try_into()
        .unwrap();
    let l2 = abi::unpack_rgb(&l2w);
    let comp = current().unwrap();
    let st = lock(&comp.state);
    let (sa, sb) = (
        st.pics
            .find(&key_of(&quad(&ta, 255, 0.0)).unwrap())
            .unwrap(),
        st.pics
            .find(&key_of(&quad(&tb, 255, 0.0)).unwrap())
            .unwrap(),
    );
    drop(st);
    assert!(desc.bg.enable && desc.bg.bilinear && l2.enable && l2.bilinear);
    assert_eq!((desc.bg.base, desc.bg.opacity), (slot_base(sa), 0x77));
    assert_eq!((l2.base, l2.opacity), (slot_base(sb), 0x87));
    assert_eq!(
        (desc.bg.fmt, l2.fmt),
        (RgbFormat::Xrgb8888, RgbFormat::Xrgb8888)
    );
    assert_eq!(
        (desc.bg.src_w, desc.bg.src_h, desc.bg.stride),
        (64, 36, 256)
    );
    // the lower picture fills the output, the upper one 24 output pixels
    // into its slide
    assert_eq!(
        (desc.bg.dst_x, desc.bg.dst_w, desc.bg.dst_h),
        (0, 1920, 1080)
    );
    assert_eq!((l2.dst_x, l2.dst_w), (24, 1896));
    // the next frame without the pair: neither layer
    super::super::frame_end();
    let (desc, words) = table(&mut file);
    assert_eq!(words[abi::OFF_FLAGS / 4] & abi::FLAG_LAYER2, 0);
    assert!(!desc.bg.enable);
    super::super::release();
}

#[test]
fn a_core_before_abi_1_7_takes_no_picture() {
    let dir = tempfile::tempdir().unwrap();
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, abi::MINOR_SPRITES);
    assert!(!pictures_possible());
    let a = png(dir.path(), "a.png", 8, 8, |_, _| [5, 5, 5]);
    let ta = texture_of(&a);
    name_pictures(&[hint(&a)]);
    rest(&ta);
    assert_eq!(settle(), 0);
    assert!(!show_pair(&quad(&ta, 0x77, 0.0), &quad(&ta, 0x87, 0.0)));
    super::super::frame_end();
    let w = table(&mut file).1;
    assert_eq!(w[abi::OFF_FLAGS / 4] & abi::FLAG_LAYER2, 0);
    // nothing written at 0x200 for an older core
    assert!(
        get(&mut file, abi::L2_ADDR, abi::L2_WORDS)
            .iter()
            .all(|&w| w == 0)
    );
    super::super::release();
}

#[test]
fn pictures_with_alpha_are_not_made() {
    let dir = tempfile::tempdir().unwrap();
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file, abi::MINOR_LAYER2);
    let path = dir.path().join("t.png");
    image::RgbaImage::from_fn(4, 4, |x, _| {
        image::Rgba([1, 2, 3, if x == 0 { 128 } else { 255 }])
    })
    .save(&path)
    .unwrap();
    let path = path.to_str().unwrap().to_owned();
    let t = texture_of(&path);
    name_pictures(&[hint(&path)]);
    rest(&t);
    assert_eq!(settle(), 0);
    assert_eq!(lock(&current().unwrap().state).pics.failed.len(), 1);
    super::super::release();
}
