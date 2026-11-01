//! Characterization tests of `SystemScreenSaver`: state machine, fades,
//! swap timeouts, media picking, controls, with fixture gamelists and the
//! null video player.

use std::rc::Rc;

use super::*;
use crate::app::system_data::{SystemData, SystemEnvironmentData};
use crate::core::components::test_util::{Recorder, screen};
use crate::core::components::video_component::tests::TestEnv;
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

/// Settings these tests change, restored to ES's defaults on drop.
const TOUCHED: &[(&str, &str)] = &[
    ("ScreenSaverBehavior", "dim"),
    ("ScreenSaverGameInfo", "never"),
    ("SlideshowScreenSaverMediaDir", ""),
    ("SlideshowScreenSaverImageFilter", ".png,.jpg"),
    ("SlideshowScreenSaverVideoFilter", ".mp4,.avi"),
    ("SlideshowScreenSaverBackgroundAudioFile", ""),
];

/// A temporary home with one "nes" system whose games have media.
struct Fixture {
    _env: TestEnv,
    dir: tempfile::TempDir,
    system: SystemDataRef,
    media_dir: String,
}

impl Fixture {
    /// `games`: (file stem, has a video, has an image).
    fn new(games: &[(&str, bool, bool)]) -> Self {
        let env = TestEnv::new();
        screen();
        let dir = tempfile::tempdir().unwrap();
        let roms = dir.path().join("roms");
        let media = dir.path().join("media");
        std::fs::create_dir_all(&roms).unwrap();
        std::fs::create_dir_all(&media).unwrap();
        for (stem, _, _) in games {
            std::fs::write(roms.join(format!("{stem}.nes")), "").unwrap();
        }
        let env_data = Rc::new(SystemEnvironmentData {
            start_path: roms.to_str().unwrap().to_owned(),
            search_extensions: vec![".nes".into()],
            launch_command: "true".into(),
            ..Default::default()
        });
        let system = SystemData::new(
            "nes",
            "Nintendo Entertainment System",
            env_data,
            "nes",
            false,
        );
        for game in system.get_root_folder().get_children().iter() {
            let stem = file_system_util::get_stem(game.get_path());
            let (_, video, image) = games.iter().find(|g| g.0 == stem).unwrap();
            if *video {
                let p = media.join(format!("{stem}.mp4"));
                std::fs::write(&p, "").unwrap();
                game.metadata
                    .borrow_mut()
                    .set("video", p.to_str().unwrap().to_owned());
            }
            if *image {
                let p = media.join(format!("{stem}.png"));
                std::fs::write(&p, "").unwrap();
                game.metadata
                    .borrow_mut()
                    .set("image", p.to_str().unwrap().to_owned());
            }
        }
        system_data::with_system_vector(|v| v.push(system.clone()));
        let media_dir = media.to_str().unwrap().to_owned();
        Self {
            _env: env,
            dir,
            system,
            media_dir,
        }
    }

    fn saver(&self) -> SystemScreenSaver {
        SystemScreenSaver::create()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        system_data::with_system_vector(|v| v.clear());
        for (key, value) in TOUCHED {
            settings::set_string(key, value);
        }
        settings::set_bool("SlideshowScreenSaverCustomMediaSource", false);
        settings::set_bool("SlideshowScreenSaverRecurse", false);
        settings::set_bool("StretchVideoOnScreenSaver", false);
        settings::set_int("ScreenSaverSwapVideoTimeout", 30000);
        settings::set_int("ScreenSaverSwapMediaTimeout", 10000);
        settings::set_string("PowerSaverMode", "disabled");
        // `omxplayer` builds default to omxplayer for the screensaver (ES's
        // `_OMX_`); these tests drive the null player, not a real process.
        settings::set_bool("ScreenSaverOmxPlayer", false);
        power_saver::update_mode();
        power_saver::running_screen_saver(false);
        let _ = &self.dir;
    }
}

fn keyboard() -> InputConfig {
    let config = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
    for (name, key) in [
        ("right", 1),
        ("left", 2),
        ("select", 3),
        ("y", 4),
        ("start", 5),
        ("a", 6),
    ] {
        config.map_input(
            name,
            Input::new(DEVICE_KEYBOARD, InputType::Key, key, 1, true),
        );
    }
    config
}

fn key(id: i32) -> Input {
    Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, false)
}

#[test]
fn dim_and_black_draw_a_translucent_or_opaque_rectangle() {
    let fx = Fixture::new(&[("a", false, false)]);
    let rec = Recorder::install(64, 48);
    for (behavior, color) in [("dim", 0x000000A0u32), ("black", 0x000000FF)] {
        settings::set_string("ScreenSaverBehavior", behavior);
        let mut ss = fx.saver();
        assert!(!ss.is_screen_saver_active());
        ss.render_screen_saver();
        assert!(rec.frame().is_empty(), "nothing drawn while inactive");

        ss.start_screen_saver(None);
        assert_eq!(ss.state(), State::ScreenSaverActive);
        assert!(ss.get_current_game().is_none());
        assert!(ss.allow_sleep());
        ss.render_screen_saver();
        let frame = rec.frame();
        assert_eq!(frame.len(), 1);
        assert!(frame[0].verts.iter().all(|v| v.col == color));

        ss.stop_screen_saver(false);
        assert!(!ss.is_screen_saver_active());
    }
    drop(renderer::deinit());
}

#[test]
fn dim_restarts_on_every_update_after_the_swap_timeout() {
    let fx = Fixture::new(&[("a", false, false)]);
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    ss.update(29_999);
    assert_eq!(ss.timer, 29_999);
    // ES quirk: the timer is never reset for "dim", so every update past
    // the timeout restarts the screensaver
    ss.update(2);
    assert_eq!(ss.state(), State::ScreenSaverActive);
    assert_eq!(ss.timer, 30_001);
    ss.update(1);
    assert_eq!(ss.timer, 30_002);
    assert_eq!(ss.state(), State::ScreenSaverActive);
}

#[test]
fn random_video_fades_and_swaps() {
    let fx = Fixture::new(&[("a", true, true), ("b", true, false), ("c", false, true)]);
    settings::set_string("ScreenSaverBehavior", "random video");
    settings::set_string("ScreenSaverGameInfo", "always");
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    assert_eq!(ss.state(), State::FadeOutWindow);
    let game = ss.get_current_game().expect("a game with a video");
    assert!(!game.get_video_path().is_empty());
    assert!(ss.video_screensaver.is_some());
    assert!(!ss.allow_sleep());
    assert!(power_saver::is_screen_saver_active());

    // game info subtitle: game name, then the system in italics
    let srt = std::fs::read_to_string(get_title_path()).unwrap();
    assert!(srt.contains(&game.get_name()));
    assert!(srt.contains("<i>Nintendo Entertainment System</i>"));
    assert!(srt.contains("00:00:01,000 --> 00:00:30,000"));

    // fade out the window, then fade in the video
    ss.update(150);
    assert!((ss.opacity() - 0.5).abs() < 1e-6);
    ss.update(200);
    assert_eq!(ss.state(), State::FadeInVideo);
    assert_eq!(ss.opacity(), 1.0);
    ss.update(300);
    assert_eq!(ss.state(), State::ScreenSaverActive);
    assert_eq!(ss.opacity(), 0.0);

    // swap after ScreenSaverSwapVideoTimeout
    ss.update(30_000);
    assert!(Rc::ptr_eq(&ss.get_current_game().unwrap(), &game));
    ss.update(1);
    assert_eq!(ss.state(), State::ScreenSaverActive);
    assert!(Rc::ptr_eq(ss.previous_game.as_ref().unwrap(), &game));
    assert_eq!(ss.timer, 0);
    assert!(!ss.get_current_game().unwrap().get_video_path().is_empty());

    ss.stop_screen_saver(false);
    assert!(ss.get_current_game().is_none() && ss.previous_game.is_none());
    assert!(ss.video_screensaver.is_none());
    assert!(!std::path::Path::new(&get_title_path()).exists());
    assert!(!power_saver::is_screen_saver_active());
}

#[test]
fn random_video_without_videos_falls_back_to_black() {
    let fx = Fixture::new(&[("a", false, true)]);
    settings::set_string("ScreenSaverBehavior", "random video");
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    assert_eq!(ss.state(), State::ScreenSaverActive);
    assert!(ss.get_current_game().is_none());
    assert!(ss.video_screensaver.is_none());
}

#[test]
fn instant_power_saver_skips_the_fade() {
    let fx = Fixture::new(&[("a", true, false)]);
    settings::set_string("ScreenSaverBehavior", "random video");
    settings::set_string("PowerSaverMode", "instant");
    power_saver::update_mode();
    let mut ss = fx.saver();
    ss.start_screen_saver(Some(fx.system.clone()));
    assert_eq!(ss.state(), State::ScreenSaverActive);
    assert!(ss.get_current_game().is_some());
}

#[test]
fn slideshow_shows_gamelist_images_with_fade() {
    let fx = Fixture::new(&[("a", false, true), ("b", false, false)]);
    let rec = Recorder::install(64, 48);
    settings::set_string("ScreenSaverBehavior", "slideshow");
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    assert_eq!(ss.state(), State::FadeOutWindow);
    assert_eq!(ss.swap_timeout, 10000);
    let game = ss.get_current_game().unwrap();
    assert!(game.get_path().ends_with("a.nes"));
    assert!(ss.image_screensaver.is_some() && ss.video_screensaver.is_none());

    // fading out: only the black background
    ss.render_screen_saver();
    assert_eq!(rec.frame().len(), 1);

    ss.update(300);
    ss.update(300);
    assert_eq!(ss.state(), State::ScreenSaverActive);
    ss.stop_screen_saver(false);
    assert!(ss.allow_sleep());
    drop(renderer::deinit());
}

#[test]
fn custom_media_lists_files_by_filter_and_picks_videos() {
    let fx = Fixture::new(&[("a", false, false)]);
    let custom = format!("{}/custom", fx.media_dir);
    std::fs::create_dir_all(format!("{custom}/sub")).unwrap();
    std::fs::write(format!("{custom}/one.png"), "").unwrap();
    std::fs::write(format!("{custom}/clip.mp4"), "").unwrap();
    std::fs::write(format!("{custom}/notes.txt"), "").unwrap();
    std::fs::write(format!("{custom}/sub/two.jpg"), "").unwrap();
    settings::set_string("SlideshowScreenSaverMediaDir", &custom);

    let mut files = SystemScreenSaver::get_custom_media_files(&custom);
    files.sort();
    assert_eq!(
        files,
        [format!("{custom}/clip.mp4"), format!("{custom}/one.png")]
    );

    settings::set_bool("SlideshowScreenSaverRecurse", true);
    assert_eq!(SystemScreenSaver::get_custom_media_files(&custom).len(), 3);

    // ES quirk: with no filters every file is listed twice
    settings::set_string("SlideshowScreenSaverImageFilter", "");
    settings::set_string("SlideshowScreenSaverVideoFilter", "");
    assert_eq!(SystemScreenSaver::get_custom_media_files(&custom).len(), 8);
    settings::set_string("SlideshowScreenSaverImageFilter", ".png,.jpg");
    settings::set_string("SlideshowScreenSaverVideoFilter", ".mp4,.avi");

    assert!(SystemScreenSaver::is_file_video("/x/clip.mp4"));
    assert!(!SystemScreenSaver::is_file_video("/x/one.png"));
    assert!(!SystemScreenSaver::is_file_video(""));
    assert!(!SystemScreenSaver::is_file_video("/x/nodot"));

    settings::set_string("ScreenSaverBehavior", "slideshow");
    settings::set_bool("SlideshowScreenSaverCustomMediaSource", true);
    let mut ss = fx.saver();
    let mut seen = Vec::new();
    ss.start_screen_saver(None);
    for _ in 0..3 {
        assert!(ss.get_current_game().is_none());
        seen.push(ss.video_screensaver.is_some());
        ss.change_media_item(true);
    }
    // 3 files (recursive): the mp4 plays as a video, the images as images
    seen.sort();
    assert_eq!(seen, [false, false, true]);
}

#[test]
fn missing_custom_media_dir_shows_an_empty_slideshow() {
    let fx = Fixture::new(&[("a", false, true)]);
    settings::set_string("ScreenSaverBehavior", "slideshow");
    settings::set_bool("SlideshowScreenSaverCustomMediaSource", true);
    settings::set_string("SlideshowScreenSaverMediaDir", "/nonexistent/media");
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    assert_eq!(ss.state(), State::FadeOutWindow);
    assert!(ss.image_screensaver.is_some());
    assert!(!ss.image_screensaver.as_ref().unwrap().has_image());
}

#[test]
fn controls_change_media_and_are_consumed() {
    let fx = Fixture::new(&[("a", true, false), ("b", true, false), ("c", true, false)]);
    let config = keyboard();

    // not a media screensaver: nothing is consumed
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    assert!(!ss.input_during_screensaver(&config, key(1)));
    ss.stop_screen_saver(false);

    settings::set_string("ScreenSaverBehavior", "random video");
    ss.start_screen_saver(None);
    let first = ss.get_current_game().unwrap();

    // unmapped inputs are swallowed
    assert!(ss.input_during_screensaver(&config, key(99)));
    // releases do nothing (but are mapped, so not consumed)
    let mut release = key(1);
    release.value = 0;
    assert!(!ss.input_during_screensaver(&config, release));

    // previous without a previous game does nothing
    assert!(!ss.input_during_screensaver(&config, key(2)));

    // next ("right" or "select")
    assert!(ss.input_during_screensaver(&config, key(1)));
    assert!(Rc::ptr_eq(ss.previous_game.as_ref().unwrap(), &first));
    assert_eq!(ss.state(), State::ScreenSaverActive);
    let second = ss.get_current_game().unwrap();

    // previous swaps back
    assert!(ss.input_during_screensaver(&config, key(2)));
    assert!(Rc::ptr_eq(&ss.get_current_game().unwrap(), &first));
    assert!(Rc::ptr_eq(ss.previous_game.as_ref().unwrap(), &second));

    assert!(ss.input_during_screensaver(&config, key(3)));
}

#[test]
fn select_game_without_a_game_does_nothing() {
    let fx = Fixture::new(&[("a", false, false)]);
    let mut ss = fx.saver();
    ss.start_screen_saver(None);
    ss.select_game(false);
    assert!(ss.is_screen_saver_active());
}

#[test]
fn media_probes_match_the_file_data_getters() {
    let fx = Fixture::new(&[("a", true, true), ("b", false, false)]);
    let images = format!("{}/images", fx.system.get_start_path());
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(format!("{images}/b-image.jpg"), "").unwrap();
    std::fs::write(format!("{images}/b-marquee.png"), "").unwrap();
    std::fs::write(format!("{images}/b-video.mp4"), "").unwrap();
    for local_art in [false, true] {
        settings::set_bool("LocalArt", local_art);
        for game in fx.system.get_root_folder().get_children().iter() {
            let p = MediaProbe::of(game);
            assert_eq!(p.video_path(local_art), game.get_video_path());
            assert_eq!(p.marquee_path(local_art), game.get_marquee_path());
            assert_eq!(p.thumbnail_path(local_art), game.get_thumbnail_path());
            assert_eq!(p.image_path(), game.get_image_path());
        }
    }
    settings::set_bool("LocalArt", false);

    let probes: Vec<MediaProbe> = fx
        .system
        .get_root_folder()
        .get_children()
        .iter()
        .map(MediaProbe::of)
        .collect();
    LAST_INDEX.store(0, Ordering::SeqCst);
    let exit = AtomicBool::new(true);
    index_media(&probes, 0, probes.len(), &exit);
    assert_eq!(LAST_INDEX.load(Ordering::SeqCst), 0, "exit stops at once");
    exit.store(false, Ordering::SeqCst);
    index_media(&probes, 0, probes.len(), &exit);
    assert_eq!(LAST_INDEX.load(Ordering::SeqCst), 2);
    // resumes where it stopped: nothing left
    index_media(&[], 2, 2, &exit);
    assert_eq!(LAST_INDEX.load(Ordering::SeqCst), 2);
    LAST_INDEX.store(0, Ordering::SeqCst);
}

#[test]
fn new_registers_with_the_window_and_creates_the_title_folder() {
    let _fx = Fixture::new(&[("a", false, false)]);
    std::fs::write(get_title_folder() + "last_title.srt", "x").ok();
    let ss = SystemScreenSaver::new();
    assert!(std::path::Path::new(&get_title_folder()).is_dir());
    assert!(!std::path::Path::new(&get_title_path()).exists());
    assert!(!ss.borrow_mut().is_screen_saver_active());
    // drop it under the test lock, not with the window at thread exit (its
    // destructor removes the title file of the current home)
    window::with(|w| w.screen_saver = None);
}
