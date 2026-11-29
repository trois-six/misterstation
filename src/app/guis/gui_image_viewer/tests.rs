//! Tests of the media viewers.

use std::fs;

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
    crate::core::utils::zip::test_zip::entries(entries)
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
    assert!(
        image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 255, 255])
    );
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
    // Batocera's `animateTo`: rising from the bottom edge, zooming and
    // fading in
    crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| {
        assert!(v.is_opening());
        assert_eq!((v.get_scale(), v.get_opacity()), (0.0, 0));
    });
    window::update(400);
    crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| {
        assert!(!v.is_opening());
        assert_eq!((v.get_scale(), v.get_opacity()), (1.0, 255));
        assert_eq!(v.get_position(), crate::core::math::Vec3::ZERO);
    });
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

/// Updates the window until `done`, failing after `WAIT`.
fn wait_for(mut done: impl FnMut() -> bool) {
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            if done() {
                return true;
            }
            window::update(16);
            false
        }),
        "timed out"
    );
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

/// The live page rendering threads (`es-pages`) of this process.
fn page_threads() -> usize {
    fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(Result::ok)
        .filter(|t| {
            fs::read_to_string(t.path().join("comm")).is_ok_and(|n| n.trim_end() == "es-pages")
        })
        .count()
}

/// Waits until no page rendering thread is left (a closed viewer's thread
/// ends after the page it renders, not joined).
fn wait_no_page_thread() {
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || page_threads() == 0),
        "a page thread is left"
    );
}

/// J1: a game's PDF manual, magazine and map are offered (GAME MEDIA, the
/// game lists' `manual` action) and open the page viewer with the `pdf`
/// feature; without it they are not offered and opening one does nothing.
/// Offering one costs a `stat`: the PDF is parsed, and its thread started,
/// only when it is opened, and the thread ends with the viewer.
#[test]
fn pdf_game_media_open_with_the_pdf_feature() {
    let env = setup();
    let media = format!("{}/media", env.roms);
    fs::create_dir_all(&media).unwrap();
    for f in ["manual.pdf", "magazine.PDF", "map.pdf"] {
        fs::write(format!("{media}/{f}"), test_util::one_page_pdf()).unwrap();
    }
    // not a PDF: offered all the same (nothing is read to offer it)
    fs::write(format!("{media}/broken.pdf"), b"not a pdf").unwrap();
    env.write("snes/Mario.nes", "");
    env.write("snes/Zelda.nes", "");
    env.write(
        "snes/gamelist.xml",
        &format!(
            "<gameList><game><path>./Mario.nes</path><name>Mario</name>\
             <manual>{media}/manual.pdf</manual><magazine>{media}/magazine.PDF</magazine>\
             <map>{media}/map.pdf</map></game>\
             <game><path>./Zelda.nes</path><name>Zelda</name>\
             <manual>{media}/broken.pdf</manual></game></gameList>"
        ),
    );
    let systems = load_systems(&env, &[("snes", "")]);
    let game = |name: &str| {
        systems[0]
            .get_root_folder()
            .get_children()
            .iter()
            .find(|g| g.get_name() == name)
            .unwrap()
            .clone()
    };
    let (mario, zelda) = (game("Mario"), game("Zelda"));
    wait_no_page_thread();

    let entries = game_media_entries(&mario);
    let labels: Vec<&str> = entries.iter().map(|(l, _)| *l).collect();
    let zelda_labels: Vec<&str> = game_media_entries(&zelda).iter().map(|(l, _)| *l).collect();
    if cfg!(feature = "pdf") {
        assert_eq!(
            labels,
            ["VIEW GAME MANUAL", "VIEW GAME MAGAZINE", "VIEW GAME MAP"]
        );
        assert_eq!(zelda_labels, ["VIEW GAME MANUAL"]);
    } else {
        assert!(labels.is_empty(), "{labels:?}");
        assert!(zelda_labels.is_empty(), "{zelda_labels:?}");
    }
    assert_eq!(page_threads(), 0);

    // each entry, and the game lists' actions, open the one-page document
    let before = window::get_gui_stack_size();
    let opens: Vec<Rc<dyn Fn()>> = entries
        .into_iter()
        .map(|(_, open)| open)
        .chain([MediaAction::Manual, MediaAction::Map].map(|action| {
            let mario = mario.clone();
            Rc::new(move || show_media(&mario, action)) as Rc<dyn Fn()>
        }))
        .collect();
    for open in opens {
        open();
        if cfg!(feature = "pdf") {
            assert_eq!(window::get_gui_stack_size(), before + 1);
            crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| {
                assert_eq!(v.count(), 1);
            });
            // (a thread names itself once started)
            assert!(
                crate::test_support::wait_until(crate::test_support::WAIT, || page_threads() == 1),
                "no page thread"
            );
            wait_for(|| {
                crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| {
                    v.kept_pages() == [0] && v.image().has_image()
                })
            });
            window::remove_gui(window::peek_gui_id().unwrap());
            window::flush_deferred();
            wait_no_page_thread();
        }
        assert_eq!(window::get_gui_stack_size(), before);
    }

    // an invalid PDF opens nothing
    show_media(&zelda, MediaAction::Manual);
    assert_eq!(window::get_gui_stack_size(), before);
    assert_eq!(page_threads(), 0);
    unload_systems();
}

/// J6: QUICK ACCESS > VIEW USER MANUAL opens `notice.pdf` with the `pdf`
/// feature; without it the entry is not offered.
#[test]
fn user_manual_opens_the_pdf_notice() {
    let _env = setup();
    let path = paths::get().user_manual.clone();
    assert!(path.ends_with("/.emulationstation/notice.pdf"), "{path}");
    fs::write(&path, test_util::one_page_pdf()).unwrap();
    wait_no_page_thread();
    let open = user_manual();
    assert_eq!(open.is_some(), cfg!(feature = "pdf"));
    assert_eq!(page_threads(), 0);
    if let Some(open) = open {
        let before = window::get_gui_stack_size();
        open();
        assert_eq!(window::get_gui_stack_size(), before + 1);
        wait_for(|| {
            crate::app::guis::gui_settings::test_util::with_top(|v: &GuiImageViewer| {
                v.count() == 1 && v.kept_pages() == [0]
            })
        });
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        wait_no_page_thread();
    }
    fs::remove_file(&path).unwrap();
}

#[cfg(feature = "pdf")]
#[test]
fn pdf_pages_render_in_memory() {
    // a one-page PDF filling its page with red
    let pdf = test_util::one_page_pdf();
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

/// Batocera's mouse in the viewer (I8): the wheel and a drag across half
/// the screen turn pages, a short drag does not, a click without a drag
/// zooms; in the zoom, the wheel zooms by a tenth, a drag pans, the L / R
/// / BACK prompts act.
#[test]
fn the_mouse_turns_pages_zooms_and_pans() {
    use crate::app::guis::gui_settings::test_util::{top_is, with_top};
    use crate::core::mouse::test_util as mouse;
    let _env = setup();
    mouse::init();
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
    window::update(400);
    let cursor = || with_top(|v: &GuiImageViewer| v.cursor());

    // the wheel: a page per notch (down is the next one)
    mouse::move_to(640, 360);
    mouse::wheel(-1);
    assert_eq!(cursor(), 1);
    mouse::wheel(1);
    assert_eq!(cursor(), 0);

    // a drag across half the screen (1280 / 2) turns a page; a shorter
    // one does not, and neither is a click
    mouse::drag((1000, 360), (300, 360), 7);
    assert_eq!(cursor(), 1);
    mouse::drag((300, 360), (1000, 360), 7);
    assert_eq!(cursor(), 0);
    mouse::drag((700, 360), (500, 360), 4);
    assert_eq!(cursor(), 0);
    assert_eq!(window::get_gui_stack_size(), before + 1);

    // a click without a drag zooms
    mouse::click(640, 360);
    assert!(top_is::<ZoomableImage>());
    window::update(16);
    window::update(400);
    let scale = || with_top(|z: &ZoomableImage| z.image.get_scale());
    let origin = || with_top(|z: &ZoomableImage| z.image.get_origin());

    // the wheel zooms by a tenth of the picture's size per notch
    let s0 = scale();
    mouse::wheel(1);
    assert!((scale() - (s0 + 0.1)).abs() < 1e-4);
    mouse::wheel(-2);
    assert!((scale() - (s0 - 0.1)).abs() < 1e-4);

    // a drag pans: the origin moves against the pointer, by the
    // picture's scaled size
    let o0 = origin();
    let (size, s) = with_top(|z: &ZoomableImage| (z.image.get_size(), z.image.get_scale()));
    mouse::drag((640, 360), (600, 340), 2);
    let o1 = origin();
    assert!((o1.x - (o0.x + 40.0 / (size.x * s))).abs() < 1e-4);
    assert!((o1.y - (o0.y + 20.0 / (size.y * s))).abs() < 1e-4);
    // released: moves no longer pan
    mouse::move_to(100, 100);
    assert_eq!(origin(), o1);

    // the prompts: R zooms in, L zooms out, BACK closes
    let prompt = |button: &str| {
        let top = window::peek_gui().unwrap();
        let acted = top.borrow_mut().help_prompt_action(button);
        window::flush_deferred();
        acted
    };
    let s1 = scale();
    assert!(prompt("r"));
    assert!((scale() - (s1 + 0.1)).abs() < 1e-4);
    assert!(prompt("l"));
    assert!((scale() - s1).abs() < 1e-4);
    assert!(!prompt("x"));
    assert!(prompt(crate::core::input_config::button_back()));
    assert!(top_is::<GuiImageViewer>());
    // the viewer's BACK closes it
    assert!(prompt(crate::core::input_config::button_back()));
    assert_eq!(window::get_gui_stack_size(), before);
    mouse::deinit();
}
