use super::*;
use crate::core::components::test_util;
use crate::core::components::theme_ext::{as_themed, is_storyboard_running};
use crate::core::components::video_component::set_test_ticks;
use crate::core::components::video_component::tests::{TestEnv, fake_ex, take};
use crate::core::theme_data::theme_flags;

/// A folder holding empty files named `names` (the parser keeps only
/// paths that exist), and its path.
fn files(names: &[&str]) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    for name in names {
        std::fs::write(dir.path().join(name), "").unwrap();
    }
    let path = dir.path().to_str().unwrap().to_owned();
    (dir, path)
}

fn video(c: &ComponentRef) -> std::cell::RefMut<'_, VideoComponent> {
    std::cell::RefMut::map(c.borrow_mut(), |c| {
        c.as_any_mut().downcast_mut::<VideoComponent>().unwrap()
    })
}

/// Whether the player was asked to play the video (it decodes).
fn started(c: &VideoComponent) -> bool {
    !c.v.playing_video_path.is_empty() && c.v.playing_video_path == c.v.video_path
}

#[test]
fn make_extras_creates_the_video_extras_of_batocera_themes() {
    let _env = TestEnv::new();
    // the playback logic, whatever player the build has
    let _starts = crate::core::video::NullPlayerStarts::new();
    test_util::screen();
    crate::core::components::register_theme_extras();
    let (_dir, d) = files(&["system.mp4"]);
    let body = format!(
        r#"<view name="system">
             <video name="console" extra="true"><path>{d}/system.mp4</path>
               <pos>0.5 0.25</pos><size>0.5 0.5</size><zIndex>-100</zIndex></video>
           </view>"#
    );
    let theme = test_util::theme_batocera(&body);
    let extras = ThemeData::make_extras(&theme, "system");
    assert_eq!(extras.len(), 1);
    {
        let c = video(&extras[0]);
        assert_eq!(c.video().video_path(), format!("{d}/system.mp4"));
        assert_eq!(c.themed_path(), format!("{d}/system.mp4"));
        assert_eq!(c.get_z_index(), -100.0);
        assert_eq!(c.get_position().x, 640.0);
        // themed: shared properties, bindings and storyboards apply
        assert!(c.theme_ext().is_some());
        // nothing opened before it shows
        assert!(!started(&c));
    }
    extras[0].borrow_mut().on_show();
    assert!(started(&video(&extras[0])));
    extras[0].borrow_mut().on_hide();
    assert!(video(&extras[0]).v.playing_video_path.is_empty());

    // RetroPie themes: ES's makeExtras has no video (logged, not created)
    let retropie = test_util::theme(&format!(
        r#"<view name="system"><video name="console" extra="true">
             <default>{d}/system.mp4</default></video></view>"#
    ));
    assert!(!retropie.is_batocera());
    assert!(ThemeData::make_extras(&retropie, "system").is_empty());
}

#[test]
fn path_default_bindings_and_enabled() {
    let _env = TestEnv::new();
    test_util::screen();
    let (_dir, d) = files(&["a.mp4", "b.mp4", "default.mp4"]);
    let theme = test_util::theme_batocera(&format!(
        r#"<view name="system">
             <video name="path"><path>{d}/a.mp4</path><default>{d}/default.mp4</default></video>
             <video name="default"><default>{d}/default.mp4</default></video>
             <video name="bound"><path>{{system:name}}</path>
               <default>{d}/default.mp4</default></video>
           </view>"#
    ));
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&theme, "system", "path", theme_flags::ALL);
    assert_eq!(c.video().video_path(), format!("{d}/a.mp4"));

    // the theme's default when there is no path
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&theme, "system", "default", theme_flags::ALL);
    assert_eq!(c.video().video_path(), format!("{d}/default.mp4"));
    // not without PATH (the grid tiles' videos)
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(
        &theme,
        "system",
        "default",
        theme_flags::ALL ^ theme_flags::PATH,
    );
    assert_eq!(c.video().video_path(), "");

    // a bound path is not played as such; the bound value is, if it
    // exists, else the default
    let ((mut c, calls), _) = fake_ex(false);
    c.apply_theme(&theme, "system", "bound", theme_flags::ALL);
    assert_eq!(c.video().video_path(), "");
    assert_eq!(c.themed_path(), "{system:name}");
    assert!(
        c.theme_ext()
            .unwrap()
            .bindings
            .iter()
            .any(|(n, _)| n == "path")
    );
    c.set_property("path", &PropValue::Str(format!("{d}/b.mp4")));
    assert_eq!(c.video().video_path(), format!("{d}/b.mp4"));
    c.set_property("path", &PropValue::Str(format!("{d}/missing.mp4")));
    assert_eq!(c.video().video_path(), format!("{d}/default.mp4"));
    assert_eq!(
        c.get_property("path"),
        Some(PropValue::Str(format!("{d}/default.mp4")))
    );

    // `enabled` false stops and forgets the video, true plays the themed
    // one again
    c.on_show();
    take(&calls);
    assert!(c.video().is_playing());
    c.set_property("enabled", &PropValue::Bool(false));
    assert_eq!(take(&calls), ["stop"]);
    assert_eq!(c.video().video_path(), "");
    c.update(16);
    assert!(take(&calls).is_empty(), "disabled: not started");
    c.set_property("enabled", &PropValue::Bool(true));
    assert_eq!(c.get_property("enabled"), Some(PropValue::Bool(true)));
    c.update(16);
    assert_eq!(take(&calls), [format!("start {d}/default.mp4")]);
}

/// A playlist of fixed videos.
struct List(Vec<String>, usize, bool);

impl VideoPlaylist for List {
    fn next_item(&mut self) -> String {
        let next = self.0.get(self.1).cloned().unwrap_or_default();
        self.1 += 1;
        next
    }
    fn rotate_on_show(&self) -> bool {
        self.2
    }
}

#[test]
fn playlists_start_when_shown_and_go_on_at_the_end() {
    let _env = TestEnv::new();
    let ((mut c, calls), at_end) = fake_ex(false);
    let list = |rotate| {
        Box::new(List(
            vec!["/v/1.mp4".into(), "/v/2.mp4".into(), "/v/3.mp4".into()],
            0,
            rotate,
        ))
    };
    c.set_playlist(Some(list(false)));
    // nothing taken before it shows
    assert_eq!(c.video().video_path(), "");
    c.on_show();
    assert_eq!(take(&calls), ["start /v/1.mp4"]);

    // the end of a video: the next one
    at_end.set(true);
    c.render(&Transform::IDENTITY);
    assert_eq!(c.video().video_path(), "/v/2.mp4");
    c.update(16);
    assert_eq!(take(&calls), ["loop", "stop", "start /v/2.mp4"]);

    // shown again: the same video unless the list rotates on show
    c.on_hide();
    c.on_show();
    assert_eq!(c.video().video_path(), "/v/2.mp4");
    c.set_playlist(Some(list(true)));
    // set while shown: taken at once
    assert_eq!(c.video().video_path(), "/v/1.mp4");
    c.on_hide();
    c.on_show();
    assert_eq!(c.video().video_path(), "/v/2.mp4");

    // an empty list: the default video, else none
    let ((mut c, _), _) = fake_ex(false);
    c.v.config.default_video_path = "/v/default.mp4".into();
    c.set_playlist(Some(Box::new(List(Vec::new(), 0, false))));
    c.on_show();
    assert_eq!(c.video().video_path(), "/v/default.mp4");
    let ((mut c, _), _) = fake_ex(false);
    c.set_video("/v/list.m3u");
    c.set_playlist(Some(Box::new(List(Vec::new(), 0, false))));
    c.on_show();
    assert_eq!(c.video().video_path(), "", "the .m3u is not played");
}

#[test]
fn an_undelayed_batocera_video_shows_at_once() {
    let _env = TestEnv::new();
    let theme = test_util::theme_batocera(
        r#"<view name="video"><video name="now"/>
             <video name="later"><delay>1</delay></video></view>"#,
    );
    let started = |theme: &Rc<ThemeData>, element: &str| {
        let ((mut c, _), _) = fake_ex(false);
        c.apply_theme(theme, "video", element, theme_flags::ALL);
        c.v.on_video_started();
        assert!(c.video().is_playing());
        c.video().fade_in()
    };
    assert_eq!(started(&theme, "now"), 1.0);
    // delayed: faded in
    assert_eq!(started(&theme, "later"), 0.0);
    // RetroPie: ES's fade from black
    let retropie = test_util::theme(r#"<view name="video"><video name="now"/></view>"#);
    assert_eq!(started(&retropie, "now"), 0.0);
}

#[test]
fn extras_leave_the_subtitle_file_alone() {
    let _env = TestEnv::new();
    crate::core::components::register_theme_extras();
    let theme = test_util::theme_batocera(
        r#"<view name="system"><video name="v" extra="true"><delay>1</delay></video></view>"#,
    );
    let extras = ThemeData::make_extras(&theme, "system");
    assert_eq!(extras.len(), 1);
    // no title folder made for them
    assert!(!std::path::Path::new(&super::super::get_title_folder()).exists());
    // the screensaver's subtitles stay when a theme's extras go
    let ((es, _), _) = fake_ex(false);
    std::fs::write(super::super::get_title_path(), "x").unwrap();
    drop(extras);
    assert!(std::path::Path::new(&super::super::get_title_path()).exists());
    drop(es);
    assert!(!std::path::Path::new(&super::super::get_title_path()).exists());
}

#[test]
fn m3u_lists_are_read_on_first_use() {
    let (_dir, d) = files(&["1.mp4", "2.mp4"]);
    let m3u = format!("{d}/list.m3u");
    let mut list = M3uVideoPlaylist::new(&m3u);
    std::fs::write(&m3u, "1.mp4\n#RESETONSHOW\nmissing.mp4\n2.mp4\n").unwrap();
    assert!(list.list.is_none());
    assert!(!list.rotate_on_show());
    assert_eq!(list.next_item(), format!("{d}/1.mp4"));
    assert!(list.rotate_on_show());
    assert_eq!(list.next_item(), format!("{d}/2.mp4"));
    assert_eq!(list.next_item(), format!("{d}/1.mp4"));
}

#[test]
fn a_delayed_video_starts_its_storyboard_with_the_video() {
    let _env = TestEnv::new();
    let _starts = crate::core::video::NullPlayerStarts::new();
    test_util::screen();
    crate::core::components::register_theme_extras();
    let (_dir, d) = files(&["a.mp4"]);
    let theme = test_util::theme_batocera(&format!(
        r#"<view name="system">
             <video name="v" extra="true"><path>{d}/a.mp4</path><delay>0.5</delay>
               <storyboard>
                 <animation property="opacity" from="0" to="1" duration="100"/>
               </storyboard>
             </video>
             <video name="now" extra="true"><path>{d}/a.mp4</path>
               <storyboard>
                 <animation property="opacity" from="0" to="1" duration="100"/>
               </storyboard>
             </video>
           </view>"#
    ));
    let extras = ThemeData::make_extras(&theme, "system");
    let running =
        |c: &ComponentRef| is_storyboard_running(as_themed(&mut *c.borrow_mut()).unwrap(), "");

    // without delay: on show
    extras[1].borrow_mut().on_show();
    assert!(running(&extras[1]));

    // delayed: paused until the video starts
    extras[0].borrow_mut().on_show();
    assert!(!running(&extras[0]));
    assert!(video(&extras[0]).video().is_start_delayed());
    extras[0].borrow_mut().render(&Transform::IDENTITY);
    assert!(!running(&extras[0]));
    set_test_ticks(Some(1600));
    extras[0].borrow_mut().render(&Transform::IDENTITY);
    assert!(!video(&extras[0]).video().is_start_delayed());
    assert!(running(&extras[0]));
}

#[test]
fn shared_properties_move_the_video() {
    let _env = TestEnv::new();
    let rec = test_util::Recorder::install(1280, 720);
    let theme = test_util::theme_batocera(
        r#"<view name="system">
             <video name="v"><pos>0 0</pos><size>0.25 0.25</size><offsetX>0.1</offsetX>
               <opacity>0.5</opacity><clipRect>0 0 0.5 0.5</clipRect></video>
           </view>"#,
    );
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&theme, "system", "v", theme_flags::ALL);
    let ext = c.theme_ext().unwrap();
    assert_eq!(ext.screen_offset, Vec2::new(128.0, 0.0));
    assert_eq!(ext.clip_rect.z, 640.0);
    assert_eq!(c.get_opacity(), 127);
    c.v.base.set_size_raw(Vec2::new(320.0, 180.0));
    assert_eq!(
        c.get_property("size"),
        Some(PropValue::Pair(Vec2::new(0.25, 0.25)))
    );
    c.set_property("color", &PropValue::Color(0x80808080));
    assert_eq!(c.get_property("color"), Some(PropValue::Color(0x80808080)));
    // drawn: the clip rectangle is pushed and popped
    c.render(&Transform::IDENTITY);
    let _ = rec.frame();
}

/// The extras' player (libVLC when built in, else FFmpeg) opens a video
/// extra's file once it shows.
#[cfg(any(feature = "ffmpeg", feature = "vlc"))]
#[test]
fn a_video_extra_plays_its_file() {
    let _env = TestEnv::new();
    crate::core::settings::set_bool("VideoAudio", false);
    let rec = test_util::Recorder::install(320, 240);
    crate::core::components::register_theme_extras();
    let fixture = format!(
        "{}/tests/fixtures/video/red_blue_64x48.mp4",
        env!("CARGO_MANIFEST_DIR")
    );
    let theme = test_util::theme_batocera(&format!(
        r#"<view name="system"><video name="console" extra="true"><path>{fixture}</path>
             <size>0.1 0.1</size></video></view>"#
    ));
    let extras = ThemeData::make_extras(&theme, "system");
    // libVLC decodes at the drawn size (Batocera's OptimizeVideo, on by
    // default: 32x24 here); FFmpeg at the file's size
    #[cfg(feature = "vlc")]
    let expected = {
        use crate::core::components::video_vlc_component::VideoVlcComponent;
        if !VideoVlcComponent::is_vlc_available() {
            crate::test_support::skip("libvlc", "libVLC unavailable");
            return;
        }
        (32, 24)
    };
    #[cfg(not(feature = "vlc"))]
    let expected = (64, 48);
    let c = &extras[0];
    c.borrow_mut().on_show();
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            if video(c).is_playing() {
                return true;
            }
            c.borrow_mut().update(16);
            c.borrow_mut().render(&Transform::IDENTITY);
            let _ = rec.frame();
            false
        }),
        "the video did not start"
    );
    assert_eq!(video(c).video().video_size(), expected);
    c.borrow_mut().on_hide();
    assert!(!video(c).is_playing());
    crate::core::settings::set_bool("VideoAudio", true);
}

#[test]
fn a_delayed_batocera_video_fades_in_over_its_snapshot() {
    let _env = TestEnv::new();
    test_util::screen();
    let theme = test_util::theme_batocera(
        r#"<view name="video">
             <video name="v"><size>0.25 0.25</size><delay>1</delay>
               <showSnapshotDelay>true</showSnapshotDelay></video>
             <video name="none"><delay>1</delay><effect>none</effect></video>
           </view>"#,
    );
    let ((mut c, calls), _) = fake_ex(false);
    c.apply_theme(&theme, "video", "v", theme_flags::ALL);
    take(&calls);
    set_test_ticks(Some(10_000));
    c.set_video("/a.mp4");
    c.on_show();
    assert!(c.video().is_start_delayed());

    // Batocera: no fade during the delay, the snapshot stays opaque
    c.update(100);
    set_test_ticks(Some(10_950));
    c.update(16);
    assert_eq!(c.video().fade_in(), 0.0);
    c.render(&Transform::IDENTITY);
    assert_eq!(c.video().static_image().get_opacity(), 255);

    // started: the picture's opacity goes up over 400 ms (cubic), the
    // snapshot fades out and shrinks (`scaleSnapshot`, the default bump)
    set_test_ticks(Some(11_000));
    c.render(&Transform::IDENTITY);
    assert!(c.is_playing());
    assert!(c.video().picture_hidden());
    c.update(200);
    assert_eq!(c.video().fade_in(), 0.5);
    assert!(!c.video().picture_hidden());
    // 0.5^3 of the alpha, white kept (ES fades from black)
    let v = c.video().picture_vertices();
    assert_eq!(v[0].col, 0xFFFF_FF00 | (255.0 * 0.125) as u32);
    c.render(&Transform::IDENTITY);
    let snapshot = c.video().static_image();
    assert_eq!(snapshot.get_opacity(), (255.0 * 0.875) as u8);
    assert!((snapshot.get_scale() - 0.875).abs() < 0.01);
    c.update(250);
    assert_eq!(c.video().fade_in(), 1.0);
    assert_eq!(c.video().picture_vertices()[0].col, 0xFFFF_FFFF);
    // the component's opacity applies to the picture (`updateColors`)
    c.set_opacity(128);
    assert_eq!(c.video().picture_vertices()[0].col, 0xFFFF_FF80);

    // `effect none`: the snapshot keeps its size
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&theme, "video", "none", theme_flags::ALL);
    assert!(!c.v.scale_snapshot);
}

#[test]
fn the_snapshot_plays_its_own_storyboard() {
    let _env = TestEnv::new();
    test_util::screen();
    let theme = test_util::theme_batocera(
        r#"<view name="video">
             <video name="v"><delay>1</delay><showSnapshotDelay>true</showSnapshotDelay>
               <storyboard event="snapshot">
                 <animation property="opacity" from="0" to="1" duration="400"/>
               </storyboard>
             </video>
             <video name="plain"><delay>1</delay></video>
           </view>"#,
    );
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&theme, "video", "v", theme_flags::ALL);
    let snapshot_running =
        |c: &VideoComponent| is_storyboard_running(&c.v.static_image, "snapshot");
    // `applyStoryboard(elem, "snapshot")`: selected, started on show
    assert!(!snapshot_running(&c));
    c.set_video("/a.mp4");
    c.on_show();
    assert!(snapshot_running(&c));
    // while it runs, it sets the snapshot's opacity itself
    c.update(100);
    c.render(&Transform::IDENTITY);
    let opacity = c.video().static_image().get_opacity();
    assert!(opacity > 0 && opacity < 255, "{opacity}");

    // another element: no storyboard left; a video without one makes no
    // Batocera state for its snapshot
    c.apply_theme(&theme, "video", "plain", theme_flags::ALL);
    assert!(!snapshot_running(&c));
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&theme, "video", "plain", theme_flags::ALL);
    assert!(Themed::theme_ext(&c.v.static_image).is_none());
}

#[test]
fn shaders_draw_their_shapes_with_the_picture() {
    use crate::core::renderer::TextureType;

    let _env = TestEnv::new();
    test_util::screen();
    let rec = test_util::Recorder::install(1280, 720);
    let theme = test_util::theme_batocera(
        r#"<view name="video">
             <video name="shadow"><shader><path>:/shaders/shadow.glsl</path></shader></video>
             <video name="scanlines"><saturation>0.5</saturation>
               <shader><path>:/shaders/scanlines.glsl</path></shader></video>
             <video name="border"><shader><path>:/shaders/border.glsl</path>
               <borderSize>4</borderSize><borderColor>FF0000FF</borderColor></shader></video>
           </view>"#,
    );
    let picture = renderer::create_texture(TextureType::Rgba, true, false, 8, 8, None);
    let draw = |element: &str| {
        let ((mut c, _), _) = fake_ex(false);
        c.apply_theme(&theme, "video", element, theme_flags::ALL);
        c.v.base.set_size_raw(Vec2::new(64.0, 48.0));
        c.v.fade_in = 1.0;
        let v = c.video().picture_vertices();
        renderer::set_matrix(&Transform::IDENTITY);
        c.video().draw_picture(&v, Some(&picture), false);
        (rec.frame(), v, c.video().picture_effects())
    };

    // shadow: the picture shrunk, the two strips first
    let (frame, v, fx) = draw("shadow");
    assert_eq!(v[3].pos, Vec2::new(58.0, 48.0 * 48.0 / 54.0));
    assert_eq!(v[3].tex, Vec2::new(1.0, 1.0));
    assert_eq!(frame.len(), 3);
    assert!(frame[0].texture.is_none() && frame[1].texture.is_none());
    assert!(frame[2].texture.is_some());
    assert_eq!(frame[0].verts[0].col, 0x0000_0080);
    assert_eq!(fx, None);

    // scanlines: one quad over the picture; the shader's saturation is
    // the element's here
    let (frame, v, fx) = draw("scanlines");
    assert_eq!(v[3].pos, Vec2::new(64.0, 48.0));
    // the dark rows: every other row of the 48
    assert_eq!(frame.len(), 1 + 24);
    assert!(frame[1..].iter().all(|c| c.texture.is_none()));
    assert!(frame[1..].iter().all(|c| c.verts[0].col == 0x0000_0080));
    assert_eq!(fx.map(|fx| fx.saturation), Some(0.5));

    // border: the picture inside it, then the bands (4 rectangles)
    let (frame, v, _) = draw("border");
    assert_eq!(v[0].pos, Vec2::new(4.0, 4.0));
    assert_eq!(v[3].pos, Vec2::new(60.0, 44.0));
    assert_eq!(frame.len(), 5);
    assert!(frame[1..].iter().all(|c| c.verts[0].col == 0xFF0000FF));

    // RetroPie: the picture alone
    let retropie = test_util::theme(r#"<view name="video"><video name="v"/></view>"#);
    let ((mut c, _), _) = fake_ex(false);
    c.apply_theme(&retropie, "video", "v", theme_flags::ALL);
    c.v.base.set_size_raw(Vec2::new(64.0, 48.0));
    let v = c.video().picture_vertices();
    c.video().draw_picture(&v, Some(&picture), false);
    assert_eq!(rec.frame().len(), 1);
}

#[test]
fn playlists_without_delay_or_snapshot_skip_their_start() {
    let _env = TestEnv::new();
    test_util::screen();
    let theme = test_util::theme_batocera(
        r#"<view name="system">
             <video name="now"/>
             <video name="delayed"><delay>1</delay></video>
             <video name="snapshot"><showSnapshotNoVideo>true</showSnapshotNoVideo></video>
           </view>"#,
    );
    struct List;
    impl VideoPlaylist for List {
        fn next_item(&mut self) -> String {
            "/a.mp4".to_owned()
        }
    }
    let skip = |element: &str, playlist: bool| {
        let ((mut c, _), _) = fake_ex(false);
        c.apply_theme(&theme, "system", element, theme_flags::ALL);
        if playlist {
            c.set_playlist(Some(Box::new(List)));
        }
        c.v.start_time_us()
    };
    assert_eq!(skip("now", true), super::super::PLAYLIST_START_US);
    assert_eq!(skip("now", false), 0);
    assert_eq!(skip("delayed", true), 0);
    assert_eq!(skip("snapshot", true), 0);
}
