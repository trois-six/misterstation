//! Tests of the media viewers.

use std::fs;
use std::io::Write as _;
use std::time::{Duration, Instant};

use super::pages::{Rgba, decode_to_fit, is_near, shrink_to_fit};
use super::*;
use crate::app::views::view_controller::test_util::{
    keyboard, load_systems, setup, unload_systems,
};
use crate::core::input_config::DEVICE_KEYBOARD;

/// A PNG of `w` x `h` pixels of `color`.
fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba(color));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A zip archive of `(name, data, deflated)` entries.
fn zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data, deflated) in entries {
        let body = if *deflated {
            let mut e =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(data).unwrap();
            e.finish().unwrap()
        } else {
            data.to_vec()
        };
        let crc = crc32fast::hash(data);
        let method: u16 = if *deflated { 8 } else { 0 };
        let offset = out.len() as u32;
        let header = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&[0, 0, 0, 0]);
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(body.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            if central {
                // comment length, disk, internal and external attributes
                h.extend_from_slice(&[0; 10]);
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name.as_bytes());
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend(&body);
        central.extend(header(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    out.extend(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn media_types_by_extension() {
    assert!(is_image("/a/b.PNG"));
    assert!(is_image("x.webp"));
    assert!(!is_image("x.svg"));
    assert!(!is_image("/a.b/c"));
    assert!(is_video("x.mkv"));
    assert!(is_audio("x.opus"));
    assert!(can_show_document("m.cbz"));
    assert!(can_show_document("m.jpg"));
    assert_eq!(can_show_document("m.pdf"), cfg!(feature = "pdf"));
    assert!(!can_show_document("m.txt"));
    assert!(!can_show_document(""));
}

#[test]
fn cbz_pages_in_reading_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("comic.cbz");
    let page = png(4, 4, [255, 0, 0, 255]);
    fs::write(
        &path,
        zip(&[
            ("b.png", &page, true),
            ("A.jpg", b"not a jpeg", false),
            ("__MACOSX/c.jpg", b"x", false),
            ("notes.txt", b"x", false),
            ("dir/", b"", false),
            ("d.JPEG", &page, false),
        ]),
    )
    .unwrap();
    let mut archive = cbz::Archive::open(path.to_str().unwrap()).unwrap();
    assert_eq!(archive.page_names(), ["A.jpg", "b.png", "d.JPEG"]);
    assert_eq!(archive.page_count(), 3);
    assert_eq!(archive.read_page(1).unwrap(), page);
    assert_eq!(archive.read_page(2).unwrap(), page);
    assert_eq!(archive.read_page(0).unwrap(), b"not a jpeg");
    assert!(archive.read_page(3).is_err());

    // a damaged page renders as nothing; a good one to the screen's size
    let mut doc = Document::open(path.to_str().unwrap()).unwrap();
    assert!(doc.render(0, 100, 100, false).is_none());
    let image = doc.render(1, 2, 2, false).unwrap();
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(&image.pixels[..4], &[255, 0, 0, 255]);
    let zoomed = doc.render(1, 2, 2, true).unwrap();
    assert_eq!((zoomed.width, zoomed.height), (4, 4));

    // not an archive, or no page
    fs::write(dir.path().join("bad.cbz"), b"nothing").unwrap();
    assert!(Document::open(dir.path().join("bad.cbz").to_str().unwrap()).is_none());
    fs::write(dir.path().join("empty.cbz"), zip(&[("a.txt", b"x", false)])).unwrap();
    assert!(Document::open(dir.path().join("empty.cbz").to_str().unwrap()).is_none());
    assert!(Document::open("/nonexistent.cbz").is_none());
}

#[test]
fn pages_shrink_to_the_screen() {
    let image = decode_to_fit(&png(40, 20, [0, 0, 255, 255]), 10, 10).unwrap();
    assert_eq!((image.width, image.height), (10, 5));
    assert!(image.pixels.chunks_exact(4).all(|p| p == [0, 0, 255, 255]));
    assert!(decode_to_fit(b"junk", 10, 10).is_none());

    // a box filter: the average of the pixels covered
    let image = Rgba {
        pixels: vec![
            0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255,
        ],
        width: 2,
        height: 2,
    };
    let small = shrink_to_fit(image.clone(), 1, 1);
    assert_eq!(small.pixels, [128, 128, 128, 255]);
    // never enlarged
    assert_eq!(shrink_to_fit(image.clone(), 10, 10), image);
}

#[test]
fn neighbour_pages_wrap() {
    assert!(is_near(0, 0, 5));
    assert!(is_near(4, 0, 5));
    assert!(is_near(1, 0, 5));
    assert!(!is_near(2, 0, 5));
    assert!(is_near(0, 4, 5));
    assert!(!is_near(0, 0, 0));
}

/// A key event through the window.
fn key(id: i32, value: i32) {
    window::input(
        &keyboard(),
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false),
    );
}

fn press(id: i32) {
    key(id, 1);
    key(id, 0);
}

const LEFT: i32 = 3;
const RIGHT: i32 = 4;
const A: i32 = 5;
const B: i32 = 6;
const LEFT_SHOULDER: i32 = 11;

#[test]
fn image_viewer_turns_pages_and_zooms() {
    let _env = setup();
    let dir = tempfile::tempdir().unwrap();
    let images: Vec<String> = (0..3)
        .map(|i| {
            let p = dir.path().join(format!("{i}.png"));
            fs::write(&p, png(8, 4, [i * 50, 0, 0, 255])).unwrap();
            p.to_str().unwrap().to_owned()
        })
        .collect();

    let before = window::get_gui_stack_size();
    show_images(&images);
    assert_eq!(window::get_gui_stack_size(), before + 1);
    let id = window::peek_gui_id().unwrap();
    let cursor =
        || crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| v.cursor());
    assert_eq!(cursor(), 0);
    press(LEFT);
    assert_eq!(cursor(), 2, "wraps around");
    press(RIGHT);
    press(RIGHT);
    assert_eq!(cursor(), 1);
    window::update(16);
    window::render();

    // A zooms, B closes the zoom then the viewer
    press(A);
    assert_eq!(window::get_gui_stack_size(), before + 2);
    window::update(16);
    window::update(400);
    key(LEFT_SHOULDER, 1);
    window::update(100);
    key(LEFT_SHOULDER, 0);
    window::render();
    press(B);
    window::flush_deferred();
    assert_eq!(window::peek_gui_id(), Some(id));
    press(B);
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), before);

    // nothing to show
    show_images(&[]);
    show_image("/nonexistent.png", false);
    show_document("/nonexistent.cbz");
    assert_eq!(window::get_gui_stack_size(), before);

    // one picture zoomed at once
    show_image(&images[0], true);
    assert!(crate::app::guis::gui_settings::test_util::top_is::<
        ZoomableImage,
    >());
    press(A);
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), before);
}

/// Updates the window until `done` or a few seconds.
fn wait_for(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        std::thread::sleep(Duration::from_millis(5));
        window::update(16);
    }
}

#[test]
fn document_viewer_keeps_three_pages() {
    let _env = setup();
    let dir = tempfile::tempdir().unwrap();
    let pages: Vec<Vec<u8>> = (0..5).map(|i| png(16, 8, [i * 40, 0, 0, 255])).collect();
    let entries: Vec<(String, &[u8], bool)> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| (format!("p{i}.png"), p.as_slice(), i % 2 == 0))
        .collect();
    let entries: Vec<(&str, &[u8], bool)> = entries
        .iter()
        .map(|(n, d, z)| (n.as_str(), *d, *z))
        .collect();
    let path = dir.path().join("manual.cbz");
    fs::write(&path, zip(&entries)).unwrap();
    let path = path.to_str().unwrap().to_owned();

    let before = window::get_gui_stack_size();
    show_document(&path);
    assert_eq!(window::get_gui_stack_size(), before + 1);
    let top = |f: &dyn Fn(&GuiImageViewer) -> bool| {
        crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| f(v))
    };
    assert!(top(&|v| v.count() == 5));
    wait_for(|| top(&|v| v.kept_pages().len() == 3));
    assert!(top(&|v| {
        let mut k = v.kept_pages();
        k.sort_unstable();
        k == [0, 1, 4] && v.image().has_image()
    }));

    press(RIGHT);
    press(RIGHT);
    wait_for(|| {
        top(&|v| {
            let mut k = v.kept_pages();
            k.sort_unstable();
            k == [1, 2, 3]
        })
    });
    window::render();

    // the zoomed page comes from its own thread
    press(A);
    wait_for(|| {
        crate::app::guis::gui_settings::test_util::with_top(|z: &ZoomableImage| z.has_zoomed_page())
    });
    press(B);
    press(B);
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), before);
}

#[test]
fn game_media_and_menu_entries() {
    let env = setup();
    let media = format!("{}/media", env.roms);
    fs::create_dir_all(&media).unwrap();
    for f in ["shot.png", "box.jpg", "map.png", "video.mp4"] {
        fs::write(format!("{media}/{f}"), png(2, 2, [0, 0, 0, 255])).unwrap();
    }
    fs::write(
        format!("{media}/manual.cbz"),
        zip(&[("1.png", &png(2, 2, [1, 1, 1, 255]), false)]),
    )
    .unwrap();
    env.write("snes/Mario.nes", "");
    env.write("snes/Zelda.nes", "");
    env.write(
        "snes/gamelist.xml",
        &format!(
            "<gameList><game><path>./Mario.nes</path><name>Mario</name>\
             <image>{media}/shot.png</image><thumbnail>{media}/missing.png</thumbnail>\
             <video>{media}/video.mp4</video><manual>{media}/manual.cbz</manual>\
             <map>{media}/map.png</map><boxart>{media}/box.jpg</boxart>\
             <fanart>{media}/shot.png</fanart></game></gameList>"
        ),
    );
    let systems = load_systems(&env, &[("snes", "")]);
    let games = systems[0].get_root_folder().get_children().clone();
    let mario = games
        .iter()
        .find(|g| g.get_name() == "Mario")
        .unwrap()
        .clone();
    let zelda = games
        .iter()
        .find(|g| g.get_name() == "Zelda")
        .unwrap()
        .clone();

    // the pictures, once each, existing only, no video or manual
    let medias = get_file_medias(&mario);
    let names: Vec<&str> = medias
        .iter()
        .map(|m| m.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(names, ["shot.png", "map.png", "box.jpg"]);
    assert!(get_file_medias(&zelda).is_empty());

    let labels: Vec<&str> = game_media_entries(&mario).iter().map(|(l, _)| *l).collect();
    assert_eq!(
        labels,
        [
            "VIEW GAME MANUAL",
            "VIEW GAME MAP",
            "VIEW FULLSCREEN VIDEO",
            "VIEW GAME MEDIA"
        ]
    );
    assert!(game_media_entries(&zelda).is_empty());

    // the game lists' actions
    let before = window::get_gui_stack_size();
    for (action, viewer) in [
        (MediaAction::Manual, "viewer"),
        (MediaAction::Map, "zoom"),
        (MediaAction::Medias, "viewer"),
        (MediaAction::Video, "video"),
    ] {
        show_media(&mario, action);
        assert_eq!(window::get_gui_stack_size(), before + 1, "{action:?}");
        let gui_settings = crate::app::guis::gui_settings::test_util::top_is::<GuiImageViewer>;
        match viewer {
            "viewer" => assert!(gui_settings()),
            "zoom" => assert!(crate::app::guis::gui_settings::test_util::top_is::<
                ZoomableImage,
            >()),
            _ => assert!(crate::app::guis::gui_settings::test_util::top_is::<
                super::super::gui_video_viewer::GuiVideoViewer,
            >()),
        }
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
    }
    show_media(&zelda, MediaAction::Manual);
    show_media(&mario, MediaAction::Cheevos);
    assert_eq!(window::get_gui_stack_size(), before);

    // the registered viewer
    register();
    let viewer = hooks::media_viewer().unwrap();
    viewer(&mario, MediaAction::Medias);
    assert_eq!(window::get_gui_stack_size(), before + 1);
    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    hooks::set_media_viewer(None);
    unload_systems();
}

#[test]
fn image_viewer_system_items() {
    let env = setup();
    let pics = format!("{}/pics", env.roms);
    fs::create_dir_all(&pics).unwrap();
    for f in ["a.png", "b.png"] {
        fs::write(format!("{pics}/{f}"), png(2, 2, [0, 0, 0, 255])).unwrap();
    }
    for f in ["a.nes", "b.nes", "c.nes"] {
        env.write(&format!("imageviewer/{f}"), "");
    }
    env.write(
        "imageviewer/gamelist.xml",
        &format!(
            "<gameList><game><path>./a.nes</path><image>{pics}/a.png</image></game>\
             <game><path>./b.nes</path><image>{pics}/b.png</image></game></gameList>"
        ),
    );
    let systems = load_systems(&env, &[("imageviewer", "")]);
    let games = systems[0].get_root_folder().get_children().clone();
    let by_name = |n: &str| games.iter().find(|g| g.get_name() == n).unwrap().clone();

    // a picture's viewer holds its folder's pictures, on it
    let before = window::get_gui_stack_size();
    open_item(&by_name("b"));
    assert_eq!(window::get_gui_stack_size(), before + 1);
    let (count, cursor) =
        crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| {
            (v.count(), v.cursor())
        });
    assert_eq!((count, cursor), (2, 1));
    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();

    // no picture: nothing; a folder: nothing
    open_item(&by_name("c"));
    open_item(&systems[0].get_root_folder().clone());
    assert_eq!(window::get_gui_stack_size(), before);
    unload_systems();
}

#[test]
fn user_manual_needs_a_viewable_file() {
    let _env = setup();
    assert!(user_manual().is_none());
    let path = paths::get().user_manual.clone();
    fs::write(&path, b"%PDF-1.4").unwrap();
    assert_eq!(user_manual().is_some(), cfg!(feature = "pdf"));
    fs::remove_file(&path).unwrap();
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_pages_render_in_memory() {
    // a one-page PDF filling its page with red
    let content = b"1 0 0 rg 0 0 200 100 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            std::str::from_utf8(content).unwrap()
        ),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        pdf.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("manual.pdf");
    fs::write(&path, pdf).unwrap();

    let mut doc = Document::open(path.to_str().unwrap()).unwrap();
    assert_eq!(doc.page_count(), 1);
    let page = doc.render(0, 100, 100, false).unwrap();
    assert_eq!((page.width, page.height), (100, 50));
    let mid = (25 * 100 + 50) * 4;
    assert_eq!(&page.pixels[mid..mid + 4], &[255, 0, 0, 255]);
    assert!(doc.render(1, 100, 100, false).is_none());
    let zoomed = doc.render(0, 0, 0, true).unwrap();
    assert!(zoomed.width > 100);
}
