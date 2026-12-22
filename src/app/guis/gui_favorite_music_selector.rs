//! Batocera's `GuiFavoriteMusicSelector` (not in ES), re-implemented from
//! its behavior, and the music entries of Batocera's menus that use it:
//!
//! * FAVORITE SONGS ([`open_select_favorite_songs`]): one switch per song
//!   of the user's and the bundled music folders (recursively, sorted by
//!   name), on for the songs of the favorites playlist; closing saves the
//!   changes to the playlist. SELECT closes too.
//! * SOUND SETTINGS rows ([`add_sound_settings_rows`], the
//!   `sound_settings_rows` hook): MUSIC VOLUME and the MUSIC group.
//! * QUICK ACCESS rows ([`add_quick_access_rows`], the
//!   `quick_access_music_rows` hook): skip to the next song, add or remove
//!   the song playing to or from the favorites.
//! * [`play_music_for_current_view`]: Batocera's music start (at startup,
//!   after a game, after the screensaver).
//!
//! Gate-open: the folders are walked, and the playlist read, only when a
//! menu showing them opens; nothing is kept once it closes.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use super::gui_menu::LiveSlider;
use super::gui_settings::{GuiSettings, SliderStore};
use super::menu_stubs::MenuFlagsRef;
use crate::app::views::view_controller::{self, ViewMode};
use crate::core::audio::{favorite_music, music};
use crate::core::audio_manager;
use crate::core::components::slider_component::SliderComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component::{self, GuiComponent};
use crate::core::locale::tr;
use crate::core::paths;
use crate::core::renderer;
use crate::core::settings;
use crate::core::streaming;
use crate::core::utils::file_system_util as fs;
use crate::core::window;

/// The theme and theme folder of the system shown, when a system or game
/// list is (`ViewController::getState().getSystem()`).
fn current_system_theme() -> Option<(Rc<crate::core::theme_data::ThemeData>, String)> {
    if !view_controller::is_initialized() {
        return None;
    }
    let state = view_controller::get().get_state();
    if !matches!(state.viewing, ViewMode::GameList | ViewMode::SystemSelect) {
        return None;
    }
    let system = state.get_system();
    Some((system.get_theme(), system.get_theme_folder().to_owned()))
}

/// Batocera's music start (`main`, `SystemScreenSaver::stopScreenSaver`,
/// `FileData::launchGame`): the playlist of the system shown
/// (`changePlaylist(theme, force)`), else a random song
/// (`playRandomMusic()`).
pub fn play_music_for_current_view(force: bool) {
    match current_system_theme() {
        Some((theme, folder)) => audio_manager::change_playlist(&theme, &folder, force),
        None => audio_manager::play_random_music(true),
    }
}

/// `changePlaylist(ViewController::get()->getState().getSystem()->
/// getTheme(), true)` of the music switches (nothing when no system is
/// shown: Batocera would crash).
fn refresh_playlist() {
    if let Some((theme, folder)) = current_system_theme() {
        audio_manager::change_playlist(&theme, &folder, true);
    }
}

/// The songs of `path`, recursively (`scan` of the selector): `(path,
/// file name without extension)`.
fn scan(path: &str, files: &mut Vec<(String, String)>) {
    for entry in fs::get_directory_files(path) {
        if entry.directory {
            scan(&entry.path, files);
        } else if music::is_audio(&entry.path) {
            let mut file_name = fs::get_file_name(&entry.path);
            if let Some(last_dot) = file_name.rfind('.') {
                file_name.truncate(last_dot);
            }
            files.push((entry.path, file_name));
        }
    }
}

/// The selector's songs: the user's music folder, then the bundled one,
/// sorted by name.
fn favorite_candidates() -> Vec<(String, String)> {
    let p = paths::get();
    let mut files = Vec::new();
    if !p.user_music.is_empty() {
        scan(&p.user_music, &mut files);
    }
    if !p.music.is_empty() {
        scan(&p.music, &mut files);
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    files
}

/// `GuiFavoriteMusicSelector::openSelectFavoriteSongs`: FAVORITE SONGS.
pub fn open_select_favorite_songs() {
    let mut s = GuiSettings::new(tr("FAVORITE SONGS"));
    s.set_close_button("select");

    let files = favorite_candidates();

    let fav: BTreeSet<String> =
        favorite_music::load_favorite_songs(&favorite_music::get_favorite_music_file_path())
            .into_iter()
            .map(|(path, _)| path)
            .collect();

    let mut switches = Vec::with_capacity(files.len());
    for (path, name) in &files {
        let sw = gui_component::make(SwitchComponent::new(false));
        sw.borrow_mut().set_state(fav.contains(path));
        s.add_with_description(name, "", Some(sw.clone()), None, false, false);
        switches.push(sw);
    }

    s.add_save_func(move || save(&files, &switches));

    let menu = s.menu().clone();
    let size = menu.borrow().get_size();
    menu.borrow_mut().set_position(
        (renderer::get_screen_width() as f32 - size.x) / 2.0,
        (renderer::get_screen_height() as f32 - size.y) / 2.0,
        0.0,
    );
    window::push_gui(gui_component::make(s));
}

/// `GuiFavoriteMusicSelector::save`: adds the songs switched on, removes
/// the songs switched off.
fn save(files: &[(String, String)], switches: &[Rc<RefCell<SwitchComponent>>]) {
    let current: BTreeSet<String> =
        favorite_music::load_favorite_songs(&favorite_music::get_favorite_music_file_path())
            .into_iter()
            .map(|(path, _)| path)
            .collect();

    for ((file_path, file_name), sw) in files.iter().zip(switches) {
        let is_checked = sw.borrow().get_state();
        let is_in_favorites = current.contains(file_path);

        if is_checked && !is_in_favorites {
            favorite_music::save_song_to_favorites(file_path, file_name);
        } else if !is_checked && is_in_favorites {
            favorite_music::remove_song_from_favorites(file_path, file_name);
        }
    }
}

/// The music rows of Batocera's `openSoundSettings`, after ES's rows.
pub fn add_sound_settings_rows(s: &mut GuiSettings, _flags: &MenuFlagsRef) {
    add_music_volume_row(s);
    add_music_rows(s);
}

/// MUSIC VOLUME (the music follows the slider).
pub fn add_music_volume_row(s: &mut GuiSettings) {
    // Music Volume
    let music_volume = gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"));
    music_volume
        .borrow_mut()
        .set_value(settings::get_int("MusicVolume") as f32);
    let live = LiveSlider::new(music_volume, |value| {
        audio_manager::set_music_volume(value.round() as i32);
    });
    s.add_with_label(tr("MUSIC VOLUME"), gui_component::make(live));
}

/// The MUSIC group of Batocera's `openSoundSettings`.
pub fn add_music_rows(s: &mut GuiSettings) {
    s.add_group(tr("MUSIC"));

    s.add_switch(
        tr("FRONTEND MUSIC"),
        "",
        "audio.bgmusic",
        true,
        Some(Rc::new(|| {
            if settings::get_bool("audio.bgmusic") {
                streaming::retry();
                audio_manager::play_random_music(true);
            } else {
                audio_manager::stop_music(true);
            }
        })),
    );

    super::gui_music_source::add_source_rows(s);

    s.add_switch(
        tr("DISPLAY SONG TITLES"),
        "",
        "audio.display_titles",
        true,
        None,
    );

    // how long to display the song titles?
    s.add_slider(
        tr("SONG TITLE DISPLAY DURATION"),
        "",
        "audio.display_titles_time",
        SliderStore::Int,
        2.0,
        120.0,
        2.0,
        "s",
        None,
    );

    s.add_switch(
        tr("ONLY PLAY SYSTEM-SPECIFIC MUSIC FOLDER"),
        "",
        "audio.persystem",
        true,
        Some(Rc::new(refresh_playlist)),
    );
    s.add_switch(
        tr("PLAY SYSTEM-SPECIFIC MUSIC"),
        "",
        "audio.thememusics",
        true,
        Some(Rc::new(refresh_playlist)),
    );
    s.add_switch(
        tr("LOWER MUSIC WHEN PLAYING VIDEO"),
        "",
        "VideoLowersMusic",
        true,
        None,
    );

    let favorite_switch = gui_component::make(SwitchComponent::new(false));
    let has_favorites = favorite_music::has_favorites();
    let should_use_favorites = settings::get_bool("audio.useFavoriteMusic") && has_favorites;
    if settings::get_bool("audio.useFavoriteMusic") && !has_favorites {
        settings::set_bool("audio.useFavoriteMusic", false);
        settings::save_file();
    }
    favorite_switch.borrow_mut().set_state(should_use_favorites);
    s.add_with_description(
        tr("PLAY ONLY SONGS FROM YOUR FAVORITES PLAYLIST"),
        "",
        Some(favorite_switch.clone()),
        None,
        false,
        false,
    );
    s.add_save_func(move || {
        let mut use_favorite = favorite_switch.borrow().get_state();
        if use_favorite && !has_favorites {
            use_favorite = false;
        }
        // Batocera bug fixed: Batocera ran this at every close of the menu,
        // so closing SOUND SETTINGS with the switch off skipped to another
        // song; only a change does it here
        if settings::get_bool("audio.useFavoriteMusic") == use_favorite {
            return;
        }
        settings::set_bool("audio.useFavoriteMusic", use_favorite);
        settings::save_file();
        // Batocera quirk: turning it on keeps the song playing, turning it
        // off starts another one
        audio_manager::play_random_music(use_favorite);
    });

    s.add_entry(
        tr("SELECTION OF FAVORITE SONGS"),
        true,
        Some(Rc::new(open_select_favorite_songs)),
        false,
        false,
    );
}

/// Closes the QUICK ACCESS menu and opens it again (Batocera's `delete s;
/// GuiMenu::openQuitMenu_static(w, true, false)`).
fn reopen_quick_access(close: &Rc<dyn Fn()>) {
    close();
    window::defer(super::gui_menu::open_quick_access_menu);
}

/// The music rows of Batocera's QUICK ACCESS menu, while a song plays.
pub fn add_quick_access_rows(s: &mut GuiSettings, close: Rc<dyn Fn()>) {
    let stream = streaming::info();
    if !audio_manager::is_song_playing() && stream.is_none() {
        return;
    }
    let mut song_name = audio_manager::get_song_name();
    let current_song_path = audio_manager::get_current_song_path();
    if let Some(service) = stream.as_ref().and_then(|i| i.service) {
        song_name = stream
            .as_ref()
            .map(streaming::Info::name)
            .unwrap_or_default();
        // no title yet
        if song_name.is_empty() {
            service.name().clone_into(&mut song_name);
        }
    }
    if song_name.is_empty() {
        return;
    }

    let skip_close = close.clone();
    s.add_with_description(
        tr("SKIP TO THE NEXT SONG"),
        &format!("{}: {song_name}", tr("NOW PLAYING")),
        None,
        Some(Rc::new(move || {
            audio_manager::next_song();
            reopen_quick_access(&skip_close);
        })),
        false,
        false,
    );
    // not in Batocera (its control center has the player)
    let player_close = close.clone();
    s.add_entry(
        tr("MUSIC PLAYER"),
        true,
        Some(Rc::new(move || {
            player_close();
            window::defer(super::gui_music_source::open_music_player);
        })),
        false,
        false,
    );
    // the favorites are local songs
    if stream.is_some() {
        return;
    }

    let favorites =
        favorite_music::load_favorite_songs(&favorite_music::get_favorite_music_file_path());
    let in_favorites = favorites.iter().any(|f| f.0 == current_song_path);

    let mut file_name_without_ext = fs::get_file_name(&current_song_path);
    if let Some(last_dot) = file_name_without_ext.rfind('.') {
        file_name_without_ext.truncate(last_dot);
    }

    if in_favorites {
        s.add_with_description(
            tr("REMOVE CURRENT SONG FROM THE FAVORITES PLAYLIST"),
            "",
            None,
            Some(Rc::new(move || {
                if favorite_music::remove_song_from_favorites(
                    &current_song_path,
                    &file_name_without_ext,
                ) {
                    audio_manager::play_random_music(true);
                    reopen_quick_access(&close);
                }
            })),
            false,
            false,
        );
    } else {
        s.add_with_description(
            tr("SAVE CURRENT SONG TO THE FAVORITES PLAYLIST"),
            "",
            None,
            Some(Rc::new(move || {
                if favorite_music::save_song_to_favorites(
                    &current_song_path,
                    &file_name_without_ext,
                ) {
                    settings::save_file();
                    audio_manager::play_random_music(true);
                    reopen_quick_access(&close);
                }
            })),
            false,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::gui_menu::tests::assert_rows;
    use crate::app::guis::gui_settings::test_util::*;
    use crate::app::guis::menu_stubs;
    use crate::core::audio::wave::test_util::{s16, wav};

    /// `~/.emulationstation/music` of the test home, holding `songs`.
    fn music_dir(songs: &[&str]) -> String {
        let dir = format!("{}/.emulationstation/music", fs::get_home_path());
        for song in songs {
            let path = format!("{dir}/{song}");
            std::fs::create_dir_all(fs::get_parent(&path)).unwrap();
            std::fs::write(&path, wav(1, 2, 44100, 16, 4, &s16(&[1; 400]))).unwrap();
        }
        dir
    }

    fn top_labels() -> Vec<String> {
        with_top(|s: &GuiSettings| labels(s.menu()))
    }

    #[test]
    fn favorite_songs_selector() {
        let env = Env::new();
        let dir = music_dir(&["b/Zelda.ogg", "Mario.mp3", "notes.txt", "Alpha.wav"]);
        favorite_music::save_song_to_favorites(&format!("{dir}/Mario.mp3"), "Mario");
        open_select_favorite_songs();
        assert_eq!(top_labels(), ["ALPHA", "MARIO", "ZELDA"]);
        with_top(|s: &GuiSettings| {
            assert!(!switch_state(s.menu(), 0));
            assert!(switch_state(s.menu(), 1));
            assert!(!switch_state(s.menu(), 2));
        });
        // Alpha on, Mario off, then close
        env.press(KEY_A);
        go_to_row(&env, 1);
        env.press(KEY_A);
        env.press(KEY_B);
        assert_eq!(
            favorite_music::load_favorite_songs(&favorite_music::get_favorite_music_file_path()),
            [(format!("{dir}/Alpha.wav"), "Alpha".to_owned())]
        );
    }

    #[test]
    fn sound_settings_music_rows() {
        let _env = Env::new();
        let mut s = GuiSettings::new("SOUND SETTINGS");
        menu_stubs::sound_settings_rows(&mut s, &MenuFlagsRef::default());
        window::push_gui(gui_component::make(s));
        let mut labels = top_labels();
        let sources = [
            "MUSIC SOURCE",
            "INTERNET RADIO",
            "PLEX",
            "JELLYFIN",
            "AUDIUS",
            "MUSIC PLAYER",
        ];
        if cfg!(feature = "music") {
            assert_eq!(labels.drain(2..8).collect::<Vec<_>>(), sources);
        }
        assert_rows(
            &labels,
            &[],
            &[
                "MUSIC VOLUME",
                "FRONTEND MUSIC",
                "DISPLAY SONG TITLES",
                "SONG TITLE DISPLAY DURATION",
                "ONLY PLAY SYSTEM-SPECIFIC MUSIC FOLDER",
                "PLAY SYSTEM-SPECIFIC MUSIC",
                "LOWER MUSIC WHEN PLAYING VIDEO",
                "PLAY ONLY SONGS FROM YOUR FAVORITES PLAYLIST",
                "SELECTION OF FAVORITE SONGS",
            ],
        );
    }

    #[test]
    fn the_favorites_switch_needs_favorites() {
        let _env = Env::new();
        settings::set_bool("audio.useFavoriteMusic", true);
        let mut s = GuiSettings::new("SOUND SETTINGS");
        add_sound_settings_rows(&mut s, &MenuFlagsRef::default());
        // no playlist: turned off at once
        assert!(!settings::get_bool("audio.useFavoriteMusic"));
    }

    #[test]
    fn music_volume_is_live() {
        let env = Env::new();
        settings::set_int("MusicVolume", 50);
        let mut s = GuiSettings::new("SOUND SETTINGS");
        add_sound_settings_rows(&mut s, &MenuFlagsRef::default());
        window::push_gui(gui_component::make(s));
        env.press(KEY_RIGHT);
        assert_eq!(settings::get_int("MusicVolume"), 51);
        assert_eq!(audio_manager::get_max_music_volume(), 7);
    }

    #[test]
    fn quick_access_rows_follow_the_song() {
        let _env = Env::new();
        let mut s = GuiSettings::new("QUICK ACCESS");
        add_quick_access_rows(&mut s, Rc::new(|| {}));
        window::push_gui(gui_component::make(s));
        assert!(top_labels().is_empty(), "no song, no rows");

        crate::core::audio::set_device_factory(Some(crate::core::audio_manager::tests::open_fake));
        let dir = music_dir(&["Song.wav"]);
        settings::set_bool("audio.bgmusic", true);
        audio_manager::resume_music();
        audio_manager::play_random_music(true);
        assert!(audio_manager::is_song_playing());

        let mut s = GuiSettings::new("QUICK ACCESS");
        add_quick_access_rows(&mut s, Rc::new(|| {}));
        window::push_gui(gui_component::make(s));
        assert_eq!(
            top_labels()[2],
            "SAVE CURRENT SONG TO THE FAVORITES PLAYLIST"
        );

        favorite_music::save_song_to_favorites(&format!("{dir}/Song.wav"), "Song");
        let mut s = GuiSettings::new("QUICK ACCESS");
        add_quick_access_rows(&mut s, Rc::new(|| {}));
        window::push_gui(gui_component::make(s));
        assert_eq!(
            top_labels()[2],
            "REMOVE CURRENT SONG FROM THE FAVORITES PLAYLIST"
        );

        audio_manager::deinit();
        crate::core::audio::set_device_factory(None);
    }
}
