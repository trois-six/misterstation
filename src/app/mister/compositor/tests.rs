//! The compositor against a sparse file standing in for `/dev/mem`.

use super::*;
use std::cell::Cell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

/// A sparse file as large as the DDR window the compositor maps.
pub(super) fn dev_mem() -> (tempfile::NamedTempFile, File) {
    let f = tempfile::NamedTempFile::new().unwrap();
    f.as_file()
        .set_len(u64::from(abi::BUF1_ADDR + abi::BUF1_SIZE))
        .unwrap();
    let file = f.reopen().unwrap();
    (f, file)
}

pub(super) fn put(file: &mut File, addr: u32, words: &[u32]) {
    file.seek(SeekFrom::Start(u64::from(addr))).unwrap();
    for w in words {
        file.write_all(&w.to_le_bytes()).unwrap();
    }
    file.flush().unwrap();
}

pub(super) fn get(file: &mut File, addr: u32, n: usize) -> Vec<u32> {
    file.seek(SeekFrom::Start(u64::from(addr))).unwrap();
    let mut b = vec![0u8; 4 * n];
    file.read_exact(&mut b).unwrap();
    b.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub(super) fn table(file: &mut File) -> (Descriptor, [u32; abi::DESC_WORDS]) {
    let w: [u32; abi::DESC_WORDS] = get(file, abi::DESC_ADDR, abi::DESC_WORDS)
        .try_into()
        .unwrap();
    (Descriptor::unpack(&w), w)
}

pub(super) fn status(frame: u32, applied: u32) -> [u32; 8] {
    [
        abi::STAT_MAGIC,
        abi::VERSION,
        frame,
        applied,
        0x27,
        0,
        1920 | 1080 << 16,
        960 | 540 << 16,
    ]
}

/// Detects the core in `path` (`moving`: the frame counter runs).
pub(super) fn detect(path: &Path, file: &mut File, moving: bool) -> Option<Compositor> {
    let frame = Cell::new(100);
    let core = std::cell::RefCell::new(file.try_clone().unwrap());
    let sleeps = Cell::new(0);
    let r = Compositor::detect(path, (960, 540), |d| {
        assert_eq!(d, DETECT_STEP);
        sleeps.set(sleeps.get() + 1);
        if moving {
            frame.set(frame.get() + 1);
            let words = [abi::STAT_MAGIC, abi::VERSION, frame.get()];
            put(&mut core.borrow_mut(), abi::STAT_ADDR, &words);
        }
    });
    if moving {
        assert_eq!(sleeps.get(), 1, "detected at the first moving counter");
    } else {
        assert_eq!(sleeps.get(), DETECT_STEPS);
    }
    r
}

#[test]
fn the_official_menu_is_not_detected() {
    let (tmp, mut file) = dev_mem();
    // nothing in DDR
    assert!(Compositor::detect(tmp.path(), (960, 540), |_| panic!("no wait")).is_none());
    // a status block left by the core before the official menu came back
    put(&mut file, abi::STAT_ADDR, &status(5000, 40));
    assert!(detect(tmp.path(), &mut file, false).is_none());
    // nothing was written
    assert_eq!(get(&mut file, abi::DESC_ADDR, 4), [0, 0, 0, 0]);
    // no /dev/mem at all
    assert!(Compositor::detect(Path::new("/nonexistent/mem"), (1, 1), |_| {}).is_none());
}

#[test]
fn a_core_of_another_major_version_is_refused_like_the_official_menu() {
    for version in [0x0000_0009, 0x0002_0000, 0x0002_0002] {
        let (tmp, mut file) = dev_mem();
        let mut words = status(5000, 40);
        words[1] = version;
        put(&mut file, abi::STAT_ADDR, &words);
        // refused at the first read, whatever its frame counter does
        let found = Compositor::detect(tmp.path(), (960, 540), |_| panic!("no wait"));
        assert!(found.is_none(), "{version:#x}");
        assert_eq!(get(&mut file, abi::DESC_ADDR, 4), [0, 0, 0, 0]);
    }
}

#[test]
fn the_core_gets_the_ui_layer_then_its_table_disabled() {
    let (tmp, mut file) = dev_mem();
    put(&mut file, abi::DESC_ADDR, &[0, 0, 7]);
    put(&mut file, abi::STAT_ADDR, &status(100, 0));
    let c = detect(tmp.path(), &mut file, true).expect("detected");
    c.publish();
    let (d, w) = table(&mut file);
    assert_eq!((w[0], w[1]), (abi::MAGIC, abi::VERSION));
    // the next even sequence after the 7 found there
    assert_eq!(d.seq, 8);
    assert_eq!(d.flags, abi::FLAG_ENABLE);
    assert_eq!(d.lfb_guard, 960 | 540 << 16);
    assert_eq!(d.bg_color, 0);
    assert_eq!(d.ui, ui_layer(RgbFormat::Xrgb8888));
    assert_eq!(
        w[abi::OFF_UI / 4],
        abi::CTRL_EN | abi::CTRL_FOLLOW_LFB | abi::ctrl_opacity(255)
    );
    assert!(!d.bg.enable && !d.video.enable);
    // unchanged: not written again
    c.publish();
    assert_eq!(table(&mut file).0.seq, 8);

    c.deactivate();
    let (d, w) = table(&mut file);
    assert_eq!((w[0], d.seq, d.flags), (abi::MAGIC, 10, 0));
    assert!(!c.video_possible());
    // nothing is published any more through a released compositor's slots
    assert!(Arc::new(c).acquire_slot(1).is_none());
}

/// The UI layer on a page: Main's window, the core's default placement
/// (what `FOLLOW_LFB` with `dst_size` 0 shows), from a base.
fn page_ui(base: u32, stride: u32, fb: (u32, u32), win: (u32, u32, u32, u32)) -> RgbLayer {
    let (step_x, offs_x) = abi::scale_nearest(fb.0, win.2);
    let (step_y, offs_y) = abi::scale_nearest(fb.1, win.3);
    RgbLayer {
        enable: true,
        follow_lfb: false,
        swap_rb: false,
        bilinear: false,
        fmt: RgbFormat::Xrgb8888,
        opacity: 255,
        base,
        stride,
        src_w: fb.0,
        src_h: fb.1,
        dst_x: win.0,
        dst_y: win.1,
        dst_w: win.2,
        dst_h: win.3,
        step_x,
        step_y,
        offs_x,
        offs_y,
    }
}

#[test]
fn a_page_shows_where_main_s_framebuffer_does() {
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 7680 * 1080,
        stride: 7680,
    };
    // 1:1 on a 1080p output; page 1 right after page 0 (the board's
    // addresses)
    assert_eq!(
        page_layer(&p, 1, (1920, 1080), (1920, 1080)),
        page_ui(0x227E_A000, 7680, (1920, 1080), (0, 0, 1920, 1080))
    );
    // integer scale, centred (`video_cmd`'s `fb_cmd1`)
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 3840 * 540,
        stride: 3840,
    };
    assert_eq!(
        page_layer(&p, 0, (960, 540), (1920, 1080)),
        page_ui(0x2200_1000, 3840, (960, 540), (0, 0, 1920, 1080))
    );
    assert_eq!(
        page_layer(&p, 0, (1280, 720), (1920, 1080)),
        page_ui(0x2200_1000, 3840, (1280, 720), (320, 180, 1280, 720))
    );
    assert_eq!(page_layer(&p, 1, (640, 480), (1920, 1080)).dst_x, 320);
    let l = page_layer(&p, 0, (1920, 1080), (3840, 2160));
    assert_eq!((l.step_x, l.offs_x, l.dst_w), (0x8000, 0x4000, 3840));
}

/// A half-size frame on a page is shown as a framebuffer of that
/// size in the same window (the official menu's 960x540 on 1080p: each
/// pixel 2x2), from the page's base with the page's stride.
#[test]
fn a_half_size_page_shows_like_a_framebuffer_of_half_the_size() {
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 7680 * 1080,
        stride: 7680,
    };
    let l = half_page_layer(
        page_layer(&p, 1, (1920, 1080), (1920, 1080)),
        None,
        Halved::Both,
    );
    assert_eq!(
        l,
        page_ui(0x227E_A000, 7680, (960, 540), (0, 0, 1920, 1080))
    );
    assert_eq!(
        (l.step_x, l.offs_x, l.step_y, l.offs_y),
        (0x8000, 0x4000, 0x8000, 0x4000)
    );
    // the window an integer scale gives (720p on a 1080p output: 1x)
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 5120 * 720,
        stride: 5120,
    };
    assert_eq!(
        half_page_layer(
            page_layer(&p, 0, (1280, 720), (1920, 1080)),
            None,
            Halved::Both
        ),
        page_ui(0x2200_1000, 5120, (640, 360), (320, 180, 1280, 720))
    );
}

/// A frame halved along one axis only is shown as a framebuffer of
/// that size in the same window: 960x1080 with `step_x` 0x8000 and
/// `step_y` 0x10000 (each pixel two output pixels wide), 1920x540 the
/// other way; inside a border, half of its inside along that axis only.
#[test]
fn a_page_halved_along_one_axis_is_scaled_along_that_axis_only() {
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 7680 * 1080,
        stride: 7680,
    };
    let full = page_layer(&p, 1, (1920, 1080), (1920, 1080));
    let l = half_page_layer(full, None, Halved::Columns);
    assert_eq!(
        l,
        page_ui(0x227E_A000, 7680, (960, 1080), (0, 0, 1920, 1080))
    );
    assert_eq!(
        (l.step_x, l.offs_x, l.step_y, l.offs_y),
        (0x8000, 0x4000, 0x1_0000, 0x8000)
    );
    let l = half_page_layer(full, None, Halved::Rows);
    assert_eq!(
        l,
        page_ui(0x227E_A000, 7680, (1920, 540), (0, 0, 1920, 1080))
    );
    assert_eq!(
        (l.step_x, l.offs_x, l.step_y, l.offs_y),
        (0x1_0000, 0x8000, 0x8000, 0x4000)
    );
    let b = FrameBorder {
        left: 39,
        top: 39,
        right: 39,
        bottom: 39,
        color: 0xFF_FFFF,
    };
    let l = half_page_layer(full, Some(&b), Halved::Columns);
    assert_eq!(
        (l.src_w, l.src_h, l.dst_x, l.dst_y, l.dst_w, l.dst_h),
        (921, 1002, 39, 39, 1842, 1002)
    );
    assert_eq!((l.step_x, l.step_y), (0x8000, 0x1_0000));
}

#[test]
fn half_size_frames_flip_through_the_table() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    set_applied(&mut file, 10);
    let window = (0, 0, 1920, 1080);
    let page = |n: u32| 0x2200_1000 + n * 3840 * 540;
    show_half_page(
        1,
        HalfPlace {
            halved: Halved::Both,
            ..HalfPlace::default()
        },
    );
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.ui, page_ui(page(1), 3840, (480, 270), window));
    assert!(!page_status().applied);
    set_applied(&mut file, d.seq);
    // a full-size frame after it: the page's whole frame again
    show_page(0);
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.ui, page_ui(page(0), 3840, (960, 540), window));
    set_applied(&mut file, d.seq);
    show_half_page(
        1,
        HalfPlace {
            halved: Halved::Both,
            ..HalfPlace::default()
        },
    );
    frame_end();
    // released while half-size: the next pages start full-size
    release();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    assert_eq!(
        table(&mut file).0.ui,
        page_ui(page(0), 3840, (960, 540), window)
    );
}

/// A half-size frame inside a frame of one color (the Sinden border): the
/// window shrinks to what lies inside it, the frame read is half of that
/// (each pixel shown 2x2, at 0x8000), the color shows around it from the
/// table's background, and a full-size page brings the whole window and
/// the black background back.
#[test]
fn a_half_size_page_inside_a_border_leaves_the_border_to_the_background() {
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 7680 * 1080,
        stride: 7680,
    };
    let b = FrameBorder {
        left: 39,
        top: 39,
        right: 39,
        bottom: 39,
        color: 0xFF_FFFF,
    };
    let l = half_page_layer(
        page_layer(&p, 1, (1920, 1080), (1920, 1080)),
        Some(&b),
        Halved::Both,
    );
    assert_eq!(
        l,
        page_ui(0x227E_A000, 7680, (921, 501), (39, 39, 1842, 1002))
    );
    assert_eq!(
        (l.step_x, l.offs_x, l.step_y, l.offs_y),
        (0x8000, 0x4000, 0x8000, 0x4000)
    );
    // a framebuffer drawn at 2x (960x540 on a 1080p output): the border's
    // pixels are the framebuffer's, two output pixels each
    let q = UiPages {
        base: 0x2200_1000,
        page_bytes: 3840 * 540,
        stride: 3840,
    };
    let b = FrameBorder {
        left: 10,
        top: 6,
        right: 10,
        bottom: 6,
        color: 0,
    };
    let l = half_page_layer(
        page_layer(&q, 0, (960, 540), (1920, 1080)),
        Some(&b),
        Halved::Both,
    );
    assert_eq!(
        (l.src_w, l.src_h, l.dst_x, l.dst_y, l.dst_w, l.dst_h),
        (470, 264, 20, 12, 1880, 1056)
    );
    // the same step for the two sizes: the nearest 2x2 of a 2x window
    // is 4x4 output pixels per half-size pixel
    assert_eq!((l.step_x, l.step_y), (0x4000, 0x4000));
}

#[test]
fn a_half_size_frame_inside_a_border_flips_through_the_table() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    // the window covers the output: the border can be left to the
    // background (a smaller framebuffer would leave black bars the
    // background color would fill)
    assert!(half_border());
    set_applied(&mut file, 10);
    // (the test pages hold a 960x540 framebuffer in a 1920x1080 window:
    // the border's pixels are two output pixels wide)
    let b = FrameBorder {
        left: 10,
        top: 10,
        right: 10,
        bottom: 10,
        color: 0x12_3456,
    };
    show_half_page(
        1,
        HalfPlace {
            border: Some(b),
            halved: Halved::Both,
            window: None,
        },
    );
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.bg_color, 0x12_3456);
    assert_eq!(
        (d.ui.dst_x, d.ui.dst_y, d.ui.dst_w, d.ui.dst_h),
        (20, 20, 1880, 1040)
    );
    assert_eq!((d.ui.src_w, d.ui.src_h), (470, 260));
    set_applied(&mut file, d.seq);
    // a full-size page: the whole window, the black background
    show_page(0);
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.bg_color, 0);
    assert_eq!(
        (d.ui.dst_x, d.ui.dst_y, d.ui.dst_w, d.ui.dst_h),
        (0, 0, 1920, 1080)
    );
    // no pages: no border to leave to the background
    release();
    assert!(!half_border());
}

/// Batocera's screen margin (a Sinden border on MiSTer): a half-size
/// frame of the whole layout screen, from the page's base, scaled into the
/// margin's inside, which the border's color surrounds: the nearest step
/// of its size into that window, a pixel of the window reading the frame's
/// pixel at `(x + 0.5) / dx / 2` of the layout screen (where the full-size
/// frame, the layout scaled by `dx` into the inside, shows it); halved
/// along one axis, that axis only.
#[test]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn a_half_size_layout_is_scaled_into_the_margin_s_window() {
    let p = UiPages {
        base: 0x2200_1000,
        page_bytes: 7680 * 1080,
        stride: 7680,
    };
    let full = page_layer(&p, 1, (1920, 1080), (1920, 1080));
    let inside = Rect::new(26, 26, 1868, 1028);
    let l = window_page_layer(full, inside, Halved::Both);
    assert_eq!(
        l,
        RgbLayer {
            step_x: 0x8390,
            step_y: 0x8679,
            offs_x: 0x8390 >> 1,
            offs_y: 0x8679 >> 1,
            ..page_ui(0x227E_A000, 7680, (960, 540), (26, 26, 1868, 1028))
        }
    );
    // the pixels of the window read where the full-size frame shows them
    let dx = 1868.0 / 1920.0;
    for x in [0u32, 1, 2, 500, 933, 934, 1866, 1867] {
        let read = (l.offs_x.unsigned_abs() + x * l.step_x) >> 16;
        let half = (f64::from(x) + 0.5) / dx / 2.0;
        assert!(
            f64::from(read) <= half && half < f64::from(read + 1),
            "pixel {x}: {read} for {half}"
        );
        assert!(read < l.src_w);
    }
    // one axis halved, the other read at the layout's size
    let l = window_page_layer(full, inside, Halved::Columns);
    assert_eq!((l.src_w, l.src_h), (960, 1080));
    assert_eq!((l.step_x, l.step_y), (0x8390, (1080 << 16) / 1028));
    let l = window_page_layer(full, inside, Halved::Rows);
    assert_eq!((l.src_w, l.src_h), (1920, 540));
    assert_eq!((l.step_x, l.step_y), ((1920 << 16) / 1868, 0x8679));
    // a framebuffer drawn at 2x (960x540 on a 1080p output): the window in
    // the framebuffer's pixels, two output pixels each
    let q = UiPages {
        base: 0x2200_1000,
        page_bytes: 3840 * 540,
        stride: 3840,
    };
    let l = window_page_layer(
        page_layer(&q, 0, (960, 540), (1920, 1080)),
        Rect::new(10, 10, 940, 520),
        Halved::Both,
    );
    assert_eq!(
        (l.src_w, l.src_h, l.dst_x, l.dst_y, l.dst_w, l.dst_h),
        (480, 270, 20, 20, 1880, 1040)
    );
    // a window past the framebuffer is cut to it
    let l = window_page_layer(full, Rect::new(26, 26, 4000, 4000), Halved::Both);
    assert_eq!((l.dst_w, l.dst_h), (1894, 1054));
}

#[test]
fn a_half_size_layout_inside_a_margin_flips_through_the_table() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    assert!(half_border());
    set_applied(&mut file, 10);
    // (the test pages hold a 960x540 framebuffer in a 1920x1080 window)
    let b = FrameBorder {
        left: 13,
        top: 13,
        right: 13,
        bottom: 13,
        color: 0x12_3456,
    };
    show_half_page(
        1,
        HalfPlace {
            border: Some(b),
            halved: Halved::Both,
            window: Some(Rect::new(13, 13, 934, 514)),
        },
    );
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.bg_color, 0x12_3456);
    assert_eq!(
        (d.ui.dst_x, d.ui.dst_y, d.ui.dst_w, d.ui.dst_h),
        (26, 26, 1868, 1028)
    );
    assert_eq!((d.ui.src_w, d.ui.src_h), (480, 270));
    assert_eq!(
        (d.ui.step_x, d.ui.step_y),
        ((480 << 16) / 1868, (270 << 16) / 1028)
    );
    set_applied(&mut file, d.seq);
    // a full-size page: the whole window, the black background
    show_page(0);
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.bg_color, 0);
    assert_eq!(
        (d.ui.dst_x, d.ui.dst_y, d.ui.dst_w, d.ui.dst_h),
        (0, 0, 1920, 1080)
    );
    release();
}

pub(super) fn with_pages(path: &Path, file: &mut File) -> UiPages {
    put(file, abi::DESC_ADDR, &[0, 0, 7]);
    put(file, abi::STAT_ADDR, &status(100, 0));
    let c = detect(path, file, true).expect("detected");
    lock(&c.state).two_pages = true;
    install(c);
    UiPages {
        base: 0x2200_1000,
        page_bytes: 3840 * 540,
        stride: 3840,
    }
}

fn set_applied(file: &mut File, seq: u32) {
    put(file, abi::STAT_ADDR + abi::S_SEQ as u32, &[seq]);
}

#[test]
fn two_pages_flip_through_the_table_and_the_applied_sequence() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert_eq!(page_mode(), Some((960, 540)));
    assert!(!pages_in_use());
    // no page shown yet: nothing to wait for
    assert!(page_status().applied);
    assert!(use_pages(pages));
    assert!(pages_in_use());
    let (d, w) = table(&mut file);
    assert_eq!(d.seq, 10);
    assert_eq!(d.flags, abi::FLAG_ENABLE);
    assert_eq!(d.lfb_guard, 960 | 540 << 16);
    let window = (0, 0, 1920, 1080);
    assert_eq!(d.ui, page_ui(0x2200_1000, 3840, (960, 540), window));
    assert_eq!(w[abi::OFF_UI / 4] & abi::CTRL_FOLLOW_LFB, 0);
    // page 0 shown from sequence 10: until the core applies it, it may
    // still read what it showed before
    assert!(!page_status().applied);
    set_applied(&mut file, 10);
    assert!(page_status().applied);

    // a frame into page 1, then its table
    show_page(1);
    frame_end();
    let (d, _) = table(&mut file);
    assert_eq!(d.seq, 12);
    let page1 = page_ui(0x2200_1000 + 3840 * 540, 3840, (960, 540), window);
    assert_eq!(d.ui, page1);
    assert!(!page_status().applied);
    set_applied(&mut file, 12);
    assert!(page_status().applied);
    // the same page again (the core stalled, frames on one page): no table
    show_page(1);
    frame_end();
    assert_eq!(table(&mut file).0.seq, 12);
    assert!(page_status().applied);
    // back to page 0; a later sequence applied counts too
    show_page(0);
    frame_end();
    assert_eq!(table(&mut file).0.ui.base, 0x2200_1000);
    assert!(!page_status().applied);
    set_applied(&mut file, 16);
    assert!(page_status().applied);

    // released: the table off, nothing to wait for, no pages
    release();
    assert_eq!(table(&mut file).0.flags, 0);
    assert!(!pages_in_use());
    assert_eq!(page_mode(), None);
    assert!(page_status().applied);
    assert!(!use_pages(pages));
}

/// The review's F5 and F9: whether Main shows the framebuffer (the
/// state's bit 1) comes with the same read, and an output that changed
/// moves Main's window from the next table.
#[test]
fn the_page_status_tells_main_s_framebuffer_hidden_and_a_new_output() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    set_applied(&mut file, 10);
    assert_eq!(
        page_status(),
        PageStatus {
            fb_shown: true,
            applied: true,
            frame: 101,
        }
    );
    // F12: Main hides the framebuffer (state 0x0C0 on the board)
    put(&mut file, abi::STAT_ADDR + abi::S_STATE as u32, &[0xC0]);
    assert!(!page_status().fb_shown);
    put(&mut file, abi::STAT_ADDR + abi::S_STATE as u32, &[0x07]);
    assert!(page_status().fb_shown);
    // a 4K output now: Main's window doubles (960x540 x4)
    put(
        &mut file,
        abi::STAT_ADDR + abi::S_OUT_SIZE as u32,
        &[3840 | 2160 << 16],
    );
    let _ = page_status();
    frame_end();
    let d = table(&mut file).0;
    assert_eq!((d.ui.dst_w, d.ui.dst_h), (3840, 2160));
    assert_eq!(d.ui.step_x, 0x4000);
    // (a status that does not measure the output changes nothing)
    put(&mut file, abi::STAT_ADDR + abi::S_OUT_SIZE as u32, &[0]);
    let _ = page_status();
    frame_end();
    assert_eq!(table(&mut file).0.ui.dst_w, 3840);
    release();
}

/// A command (or the display declining page 1) turns the pages off: the
/// UI follows Main's framebuffer again at once; on again, the display
/// maps them again.
#[test]
fn the_two_pages_go_off_and_on_again() {
    assert!(!set_two_pages(false));
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    show_page(1);
    frame_end();
    assert!(!table(&mut file).0.ui.follow_lfb);
    assert!(set_two_pages(false));
    assert!(table(&mut file).0.ui.follow_lfb);
    assert!(!pages_in_use());
    assert_eq!(page_mode(), None);
    assert!(set_two_pages(true));
    assert_eq!(page_mode(), Some((960, 540)));
    assert!(use_pages(pages));
    assert_eq!(table(&mut file).0.ui.base, 0x2200_1000);
    release();
}

#[test]
fn pages_need_the_two_page_mode_and_a_measured_output() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    let c = current().unwrap();
    lock(&c.state).two_pages = false;
    assert_eq!(page_mode(), None);
    assert!(!use_pages(pages));
    {
        let mut st = lock(&c.state);
        st.two_pages = true;
        st.out = (0, 0);
    }
    assert!(!use_pages(pages));
    // the UI keeps following Main's framebuffer
    assert!(table(&mut file).0.ui.follow_lfb);
    release();
}

#[test]
fn a_crash_or_a_stale_table_leaves_the_core_on_main_s_framebuffer() {
    let (tmp, mut file) = dev_mem();
    let pages = with_pages(tmp.path(), &mut file);
    assert!(use_pages(pages));
    show_page(1);
    frame_end();
    let seq = table(&mut file).0.seq;
    // the panic hook's path, through the compositor `install` registered,
    // even with the compositor's state locked (the panicking thread's)
    let c = current().unwrap();
    let guard = lock(&c.state);
    clear_on_crash();
    drop(guard);
    let (d, w) = table(&mut file);
    assert_eq!((w[0], d.flags, d.seq), (abi::MAGIC, 0, seq + 2));
    release();
    // released: no longer registered (a later crash writes nothing there)
    let seq = table(&mut file).0.seq;
    put(
        &mut file,
        abi::DESC_ADDR + abi::OFF_FLAGS as u32,
        &[abi::FLAG_ENABLE],
    );
    clear_on_crash();
    assert_eq!(table(&mut file).0.seq, seq);
    drop(c);

    // a table left on page 1 by a killed run
    let (tmp, mut file) = dev_mem();
    let left = Descriptor {
        seq: 40,
        flags: abi::FLAG_ENABLE,
        ui: page_ui(0x227E_A000, 7680, (1920, 1080), (0, 0, 1920, 1080)),
        ..Descriptor::default()
    }
    .pack();
    put(&mut file, abi::DESC_ADDR, &left);
    // no status block (the core never ran): kept
    assert!(!clear_stale_table_at(tmp.path()));
    assert_eq!(table(&mut file).0.flags, abi::FLAG_ENABLE);
    // the core's block (running, or left in DDR)
    put(&mut file, abi::STAT_ADDR, &status(5, 40));
    assert!(clear_stale_table_at(tmp.path()));
    let (d, _) = table(&mut file);
    assert_eq!((d.flags, d.seq), (0, 42));
    // already off: nothing written
    assert!(!clear_stale_table_at(tmp.path()));
    assert_eq!(table(&mut file).0.seq, 42);
    assert!(!clear_stale_table_at(Path::new("/nonexistent/mem")));
}
