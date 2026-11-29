//! The page of a camera group against a sparse file standing in for
//! `/dev/mem`: the upload, the background layer of the table, the buffer
//! shared with the moving bottom image's pictures.

use std::io::{Read, Seek, SeekFrom};

use super::super::tests::{detect, dev_mem, put, status, table};
use super::super::{install, release};
use super::*;
use crate::app::mister::compositor::video::Display;

/// The core installed with two UI pages on a 960x540 framebuffer shown
/// 2x on a 1080p output, applying every table at once.
fn core(path: &std::path::Path, file: &mut std::fs::File) {
    put(file, abi::STAT_ADDR, &status(1, 0));
    let c = detect(path, file, true).unwrap();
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

/// What the core applied: the last table.
fn applied(file: &mut std::fs::File) {
    let seq = table(file).0.seq;
    put(file, abi::STAT_ADDR, &status(2, seq));
}

fn bytes(file: &mut std::fs::File, addr: u32, n: usize) -> Vec<u8> {
    file.seek(SeekFrom::Start(u64::from(addr))).unwrap();
    let mut b = vec![0u8; n];
    file.read_exact(&mut b).unwrap();
    b
}

/// A `w` x `h` page, pixel (`x`, `y`) `x ^ y * 7`.
fn image(id: u64, w: u32, h: u32) -> PageImage {
    PageImage {
        id,
        width: w,
        height: h,
        pixels: (0..w * h)
            .map(|i| u16::try_from((i % w) ^ (i / w * 7) & 0xFFFF).unwrap())
            .collect(),
    }
}

/// `show_camera_page` until the page is ready (the upload thread).
fn shown(file: &mut std::fs::File, id: u64, x: i32, y: i32) -> bool {
    for _ in 0..500 {
        applied(file);
        if show_camera_page(id, x, y) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

#[test]
fn a_page_is_uploaded_then_shown_in_the_background_layer() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    assert!(page_possible());
    applied(&mut file);
    assert!(page_free());
    assert!(upload_page(image(1, 1920, 540)));
    assert!(shown(&mut file, 1, 100, 0));
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    let bg = desc.bg;
    assert!(bg.enable && !bg.follow_lfb && !bg.swap_rb);
    assert_eq!((bg.fmt, bg.opacity), (RgbFormat::Rgb565, 255));
    // the screen's window of the page, 100 pixels in, in Main's window
    assert_eq!((bg.base, bg.stride), (PAGE_ADDR + 200, 3840));
    assert_eq!((bg.src_w, bg.src_h), (960, 540));
    assert_eq!((bg.dst_x, bg.dst_y, bg.dst_w, bg.dst_h), (0, 0, 1920, 1080));
    assert_eq!(
        (bg.step_x, bg.step_y, bg.offs_x, bg.offs_y),
        (0x8000, 0x8000, 0x4000, 0x4000)
    );
    // the UI the same window, premultiplied
    assert_eq!(desc.ui.fmt, RgbFormat::Pargb8888);
    assert_eq!((desc.ui.dst_w, desc.ui.step_x), (bg.dst_w, bg.step_x));
    assert!(!desc.video.enable);
    // the pixels, row by row
    let want = image(1, 1920, 540);
    for y in [0u32, 1, 17, 539] {
        let got = bytes(&mut file, PAGE_ADDR + y * 3840, 3840);
        let row: Vec<u8> = want.pixels[(y * 1920) as usize..((y + 1) * 1920) as usize]
            .iter()
            .flat_map(|p| p.to_le_bytes())
            .collect();
        assert_eq!(got, row, "row {y}");
    }
    // a frame without it: the layer goes off, the UI opaque again
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    assert!(!desc.bg.enable);
    assert_eq!(desc.ui.fmt, RgbFormat::Xrgb8888);
    release();
    assert!(!show_camera_page(1, 0, 0));
}

#[test]
fn a_new_page_waits_for_the_core_to_leave_the_buffer() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    applied(&mut file);
    assert!(upload_page(image(1, 960, 1080)));
    assert!(shown(&mut file, 1, 0, 540));
    super::super::frame_end();
    let (desc, _) = table(&mut file);
    assert_eq!(desc.bg.base, PAGE_ADDR + 540 * 1920);
    // the table shows it: the buffer is not free, even once applied
    applied(&mut file);
    assert!(!page_free());
    // a table without it, not applied yet: still not free
    super::super::frame_end();
    assert!(!page_free());
    applied(&mut file);
    assert!(page_free());
    assert!(upload_page(image(2, 960, 1080)));
    // the old page is gone with it
    assert!(!show_camera_page(1, 0, 0));
    assert!(shown(&mut file, 2, 0, 0));
    release();
}

#[test]
fn pages_that_do_not_fit_are_refused() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    applied(&mut file);
    // narrower than the screen, over the buffer, the wrong pixel count
    assert!(!upload_page(image(1, 900, 540)));
    assert!(!upload_page(image(1, 3840, 1100)));
    let mut short = image(1, 1920, 540);
    short.pixels.pop();
    assert!(!upload_page(short));
    // a page shown past its edge is not
    assert!(upload_page(image(3, 1920, 540)));
    assert!(shown(&mut file, 3, 960, 0));
    assert!(!show_camera_page(3, 961, 0));
    assert!(!show_camera_page(3, 0, 1));
    assert!(!show_camera_page(3, -1, 0));
    release();
}

#[test]
fn a_video_keeps_the_pages_off() {
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    let c = current().unwrap();
    assert!(c.claim_video(4));
    assert!(!page_possible());
    c.release_video(4);
    assert!(page_possible());
    release();
    assert!(!page_possible());
    assert!(!page_free());
}

#[test]
fn the_pictures_of_a_moving_bottom_image_and_a_page_share_the_buffer() {
    use crate::core::renderer::{BackgroundQuad, Rect, Texture, TextureType};
    let (tmp, mut file) = dev_mem();
    core(tmp.path(), &mut file);
    let tex = Texture::new(
        TextureType::Rgba,
        true,
        false,
        16,
        16,
        Some(&[255u8; 16 * 16 * 4]),
    );
    let q = BackgroundQuad {
        texture: &tex,
        flipped: false,
        rect: [0.0, 0.0, 960.0, 540.0],
        tex: [0.0, 0.0, 1.0, 1.0],
        clip: Rect::new(0, 0, 960, 540),
        alpha: 255,
    };
    let picture = |file: &mut std::fs::File| {
        for _ in 0..500 {
            applied(file);
            if super::super::show_background(&q) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    };
    assert!(picture(&mut file));
    super::super::frame_end();
    // the picture shown: no page written over it
    applied(&mut file);
    assert!(!page_free());
    super::super::frame_end();
    applied(&mut file);
    assert!(page_free());
    assert!(upload_page(image(1, 1920, 540)));
    let c = current().unwrap();
    assert!(!lock(&c.state).bg.has_pictures());
    // while it is written, no picture
    assert!(!super::super::show_background(&q));
    assert!(shown(&mut file, 1, 0, 0));
    super::super::frame_end();
    // while it is shown, no picture either
    applied(&mut file);
    assert!(!super::super::show_background(&q));
    // a picture written over it: the page is gone
    super::super::frame_end();
    assert!(picture(&mut file));
    assert!(!show_camera_page(1, 0, 0));
    release();
}
