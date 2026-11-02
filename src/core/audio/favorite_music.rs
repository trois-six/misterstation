//! Batocera's `FavoriteMusicManager` (not in ES), re-implemented from its
//! behavior: the favorite songs playlist, `favorites.m3u` in the user's
//! music folder, one `path;name` line per song (`name` is the file name
//! without its extension). With `audio.useFavoriteMusic`, the background
//! music only plays these songs.
//!
//! The file is read when the music picks a song with the setting on, and
//! when the menus that show the playlist open; nothing is kept in memory.

use std::io::Write;

use crate::core::paths;
use crate::core::settings;

/// The playlist's file name.
pub const FAVORITES_FILE: &str = "favorites.m3u";

/// `getFavoriteMusicPath`: the user's music folder (`music` path), else
/// the bundled one (`system.music`).
pub fn get_favorite_music_path() -> String {
    let p = paths::get();
    if !p.user_music.is_empty() {
        return p.user_music.clone();
    }
    p.music.clone()
}

/// `getFavoriteMusicFilePath`.
pub fn get_favorite_music_file_path() -> String {
    combine(&get_favorite_music_path(), FAVORITES_FILE)
}

/// `Utils::FileSystem::combine`.
fn combine(path: &str, name: &str) -> String {
    if path.is_empty() {
        return name.to_owned();
    }
    if path.ends_with('/') {
        format!("{path}{name}")
    } else {
        format!("{path}/{name}")
    }
}

/// `Utils::FileSystem::readAllLines`: the lines (UTF-8 BOM skipped), or
/// none when the file cannot be read. `\r` is kept, as `std::getline`
/// does.
fn read_all_lines(file_name: &str) -> Vec<String> {
    let Ok(bytes) = std::fs::read(file_name) else {
        return Vec::new();
    };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    // getline does not return the empty piece after a final newline
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `loadFavoriteSongs(favoritesFile)`: the `(path, name)` pairs of the
/// lines holding a `;` (split at the first one).
pub fn load_favorite_songs(favorites_file: &str) -> Vec<(String, String)> {
    read_all_lines(favorites_file)
        .iter()
        .filter(|line| !line.is_empty())
        .filter_map(|line| {
            line.split_once(';')
                .map(|(path, name)| (path.to_owned(), name.to_owned()))
        })
        .collect()
}

/// `saveSongToFavorites(path, name)`: appends `path;name` unless that line
/// is already there. Returns whether it was added.
pub fn save_song_to_favorites(path: &str, name: &str) -> bool {
    let favorites_file = get_favorite_music_file_path();
    let entry = format!("{path};{name}");
    if read_all_lines(&favorites_file).contains(&entry) {
        return false;
    }

    let Ok(mut ofs) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&favorites_file)
    else {
        return false;
    };
    writeln!(ofs, "{entry}").is_ok()
}

/// `removeSongFromFavorites(path, name)`: removes the first `path;name`
/// line. When none is left the file is deleted and
/// `audio.useFavoriteMusic` turned off (and saved). Returns whether the
/// song was removed.
pub fn remove_song_from_favorites(path: &str, name: &str) -> bool {
    let favorites_file = get_favorite_music_file_path();
    if !std::path::Path::new(&favorites_file).exists() {
        return false;
    }

    let mut lines = read_all_lines(&favorites_file);
    let entry = format!("{path};{name}");
    let Some(i) = lines.iter().position(|l| *l == entry) else {
        return false;
    };
    lines.remove(i);

    if lines.is_empty() {
        let _ = std::fs::remove_file(&favorites_file);
        if settings::get_bool("audio.useFavoriteMusic") {
            settings::set_bool("audio.useFavoriteMusic", false);
            settings::save_file();
        }
    } else {
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        if std::fs::write(&favorites_file, text).is_err() {
            return false;
        }
    }

    true
}

/// Whether the playlist exists and holds a song (the SOUND SETTINGS and
/// QUICK ACCESS menus' `hasFavorites`).
pub fn has_favorites() -> bool {
    let favorites_file = get_favorite_music_file_path();
    std::path::Path::new(&favorites_file).exists()
        && !load_favorite_songs(&favorites_file).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::file_system_util;

    #[test]
    fn playlist_lines_are_kept_in_order() {
        let _lock = file_system_util::test_home_lock();
        let home = tempfile::tempdir().unwrap();
        file_system_util::set_home_path(home.path().to_str().unwrap());
        let music = format!("{}/.emulationstation/music", home.path().to_str().unwrap());
        std::fs::create_dir_all(&music).unwrap();
        assert_eq!(get_favorite_music_path(), music);
        let file = get_favorite_music_file_path();
        assert_eq!(file, format!("{music}/favorites.m3u"));

        assert!(!has_favorites());
        assert!(load_favorite_songs(&file).is_empty());
        assert!(save_song_to_favorites("/m/a.mp3", "a"));
        assert!(save_song_to_favorites("/m/b;c.ogg", "b;c"));
        assert!(!save_song_to_favorites("/m/a.mp3", "a"), "already there");
        assert!(has_favorites());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "/m/a.mp3;a\n/m/b;c.ogg;b;c\n"
        );
        // split at the first ';'
        assert_eq!(
            load_favorite_songs(&file),
            [
                ("/m/a.mp3".to_owned(), "a".to_owned()),
                ("/m/b".to_owned(), "c.ogg;b;c".to_owned())
            ]
        );

        settings::set_bool("audio.useFavoriteMusic", true);
        assert!(!remove_song_from_favorites("/m/zzz.mp3", "zzz"));
        assert!(remove_song_from_favorites("/m/a.mp3", "a"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "/m/b;c.ogg;b;c\n");
        assert!(settings::get_bool("audio.useFavoriteMusic"));
        // the last one removes the file and the setting
        assert!(remove_song_from_favorites("/m/b;c.ogg", "b;c"));
        assert!(!std::path::Path::new(&file).exists());
        assert!(!settings::get_bool("audio.useFavoriteMusic"));
        assert!(!remove_song_from_favorites("/m/b;c.ogg", "b;c"));
    }

    #[test]
    fn bom_blank_and_malformed_lines() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.m3u");
        std::fs::write(&file, "\u{feff}/x.mp3;x\n\nno separator\r\n/y.ogg;y\r\n").unwrap();
        assert_eq!(
            load_favorite_songs(file.to_str().unwrap()),
            [
                ("/x.mp3".to_owned(), "x".to_owned()),
                ("/y.ogg".to_owned(), "y\r".to_owned())
            ]
        );
    }
}
