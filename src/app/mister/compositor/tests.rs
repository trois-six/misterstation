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
