//! Batocera's `SystemRandomPlaylist` (`es-app/src/SystemRandomPlaylist`),
//! re-implemented from its behavior for the system view's extras whose
//! path is `{random...}`: a random game media of the system each time the
//! extra asks for one. `video` extras (`{random}`) play the game videos;
//! `image` extras show the game images (`{random}`, `{random:image}`),
//! thumbnails (`{random:thumbnail}`), marquees (`{random:marquee}`), fan
//! art (`{random:fanart}`, the thumbnails when no game has one) or title
//! shots (`{random:titleshot}`), a new one every 10 s while the system is
//! shown (`IPlaylist::getDelay`).
//!
//! The games are walked when the system's extras first show (its first
//! selection), once per media type for the extras of a system (Batocera's
//! `mFileCache`, cleared after each system); Batocera walks every system's
//! games when the system view is built.

use std::rc::Rc;

use crate::app::file_data::{FileData, FileType};
use crate::app::system_data::SystemDataRef;
use crate::core::components::image_playlist::ImagePlaylist;
use crate::core::components::video_component::VideoPlaylist;
use crate::core::utils::file_system_util;

/// `SystemRandomPlaylist::PlaylistType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaType {
    Image,
    Thumbnail,
    Marquee,
    Fanart,
    Titleshot,
    Video,
}

impl MediaType {
    /// The type of an image extra's `{random...}` path (Batocera:
    /// `{random}` and any other name are images).
    pub fn of_image_path(path: &str) -> Self {
        match path {
            "{random:thumbnail}" => MediaType::Thumbnail,
            "{random:marquee}" => MediaType::Marquee,
            "{random:fanart}" => MediaType::Fanart,
            "{random:titleshot}" => MediaType::Titleshot,
            _ => MediaType::Image,
        }
    }

    /// The game's media of this type (empty when it has none).
    fn path_of(self, file: &FileData) -> String {
        match self {
            MediaType::Image => file.get_image_path(),
            MediaType::Thumbnail => file.get_thumbnail_path(),
            MediaType::Marquee => file.get_marquee_path(),
            MediaType::Fanart => file.metadata.borrow().get("fanart").to_owned(),
            MediaType::Titleshot => file.metadata.borrow().get("titleshot").to_owned(),
            MediaType::Video => file.get_video_path(),
        }
    }
}

/// The media of `kind` of every game of `system`'s tree, displayed or not
/// (local art included); for fan art, the thumbnails when no game has
/// any.
pub fn collect(system: &SystemDataRef, kind: MediaType) -> Vec<String> {
    let files = system
        .get_root_folder()
        .get_files_recursive(FileType::Game as u32, false);
    let mut paths: Vec<String> = files
        .iter()
        .map(|file| kind.path_of(file))
        .filter(|path| !path.is_empty())
        .collect();
    if kind == MediaType::Fanart && paths.is_empty() {
        paths = files
            .iter()
            .map(|file| file.get_thumbnail_path())
            .filter(|path| !path.is_empty())
            .collect();
    }
    paths
}

/// `SystemRandomPlaylist(system, type)`.
pub struct SystemRandomPlaylist {
    system: SystemDataRef,
    kind: MediaType,
    /// `mPaths`, `None` until the first item is asked for (`mFirstRun`).
    paths: Option<Rc<[String]>>,
}

impl std::fmt::Debug for SystemRandomPlaylist {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemRandomPlaylist")
            .field("system", &self.system.get_name())
            .field("kind", &self.kind)
            .field("paths", &self.paths.as_ref().map(|p| p.len()))
            .finish()
    }
}

impl SystemRandomPlaylist {
    /// The videos of `system`'s games.
    pub fn video(system: SystemDataRef) -> Self {
        Self {
            system,
            kind: MediaType::Video,
            paths: None,
        }
    }

    /// The media of `kind` of `system`'s games, `paths` when already
    /// walked (the extras of a system share one walk per type).
    pub fn with_paths(system: SystemDataRef, kind: MediaType, paths: Rc<[String]>) -> Self {
        Self {
            system,
            kind,
            paths: Some(paths),
        }
    }

    /// `getNextItem`: a random path of the list that exists, else the
    /// next existing one after it (wrapping); empty when none exists.
    fn next(&mut self) -> String {
        let paths = self
            .paths
            .get_or_insert_with(|| collect(&self.system, self.kind).into());
        if paths.is_empty() {
            return String::new();
        }
        let start = rand::random_range(0..paths.len());
        // File not found ? Try the next file...
        (0..paths.len())
            .map(|i| &paths[(start + i) % paths.len()])
            .find(|path| file_system_util::exists(path))
            .cloned()
            .unwrap_or_default()
    }
}

impl VideoPlaylist for SystemRandomPlaylist {
    fn next_item(&mut self) -> String {
        self.next()
    }
}

impl ImagePlaylist for SystemRandomPlaylist {
    fn next_item(&mut self) -> String {
        self.next()
    }

    /// Batocera bug fixed: the image kept the texture of every image it
    /// showed (`mPlaylistCache`), one more every 10 s among all the
    /// system's games; the textures are shared and loaded as any image's.
    fn caches_textures(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;

    #[test]
    fn a_random_existing_game_video() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList>\
             <game><path>./a.nes</path><video>./videos/a.mp4</video></game>\
             <game><path>./b.nes</path><video>./videos/missing.mp4</video></game>\
             <game><path>./c.nes</path></game>\
             </gameList>",
        );
        env.write("nes/videos/a.mp4", "");
        let nes = add_system(&env, "nes", &["a.nes", "b.nes", "c.nes"]);
        let mut playlist = SystemRandomPlaylist::video(nes);
        // the missing video is skipped, whichever is drawn
        for _ in 0..8 {
            assert_eq!(
                VideoPlaylist::next_item(&mut playlist),
                format!("{}/nes/videos/a.mp4", env.roms)
            );
        }
        assert!(!VideoPlaylist::rotate_on_show(&playlist));

        // no video at all: nothing
        let snes = add_system(&env, "snes", &["d.nes"]);
        assert_eq!(
            VideoPlaylist::next_item(&mut SystemRandomPlaylist::video(snes)),
            ""
        );
    }

    #[test]
    fn image_media_types_and_the_fan_art_fallback() {
        let env = setup();
        env.write(
            "nes/gamelist.xml",
            "<gameList>\
             <game><path>./a.nes</path><image>./i/a.png</image><thumbnail>./t/a.png</thumbnail>\
             <marquee>./m/a.png</marquee><titleshot>./s/a.png</titleshot></game>\
             <game><path>./b.nes</path><fanart>./f/b.png</fanart></game>\
             </gameList>",
        );
        let nes = add_system(&env, "nes", &["a.nes", "b.nes"]);
        let r = &env.roms;
        assert_eq!(
            MediaType::of_image_path("{random}"),
            MediaType::of_image_path("{random:image}")
        );
        for (path, expected) in [
            ("{random:image}", vec![format!("{r}/nes/i/a.png")]),
            ("{random:thumbnail}", vec![format!("{r}/nes/t/a.png")]),
            ("{random:marquee}", vec![format!("{r}/nes/m/a.png")]),
            ("{random:fanart}", vec![format!("{r}/nes/f/b.png")]),
            ("{random:titleshot}", vec![format!("{r}/nes/s/a.png")]),
        ] {
            assert_eq!(
                collect(&nes, MediaType::of_image_path(path)),
                expected,
                "{path}"
            );
        }

        // no fan art at all: the thumbnails
        env.write(
            "snes/gamelist.xml",
            "<gameList><game><path>./a.nes</path><thumbnail>./t/a.png</thumbnail></game></gameList>",
        );
        let snes = add_system(&env, "snes", &["a.nes"]);
        assert_eq!(
            collect(&snes, MediaType::Fanart),
            vec![format!("{r}/snes/t/a.png")]
        );

        // an image list draws among existing files, changes every 10 s
        // and keeps no texture
        env.write("nes/t/a.png", "");
        let paths: Rc<[String]> = collect(&nes, MediaType::Thumbnail).into();
        let mut list = SystemRandomPlaylist::with_paths(nes, MediaType::Thumbnail, paths);
        assert_eq!(
            ImagePlaylist::next_item(&mut list),
            format!("{r}/nes/t/a.png")
        );
        assert_eq!(ImagePlaylist::delay(&list), 10000);
        assert!(!ImagePlaylist::rotate_on_show(&list));
        assert!(!list.caches_textures());
    }
}
