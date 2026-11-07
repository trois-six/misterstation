//! Batocera's `SystemRandomPlaylist` (`es-app/src/SystemRandomPlaylist`),
//! re-implemented from its behavior for the system view's `video` extras
//! whose path is `{random}`: a random game video of the system each time
//! the extra asks for one.
//!
//! The games are walked the first time a video is asked for, that is when
//! the system is first selected (Batocera walks every system's games when
//! the system view is built). Image extras' `{random:...}` paths are not
//! handled yet (see the theme rendering notes).

use crate::app::file_data::FileType;
use crate::app::system_data::SystemDataRef;
use crate::core::components::video_component::VideoPlaylist;
use crate::core::utils::file_system_util;

/// `SystemRandomPlaylist(system, VIDEO)`.
pub struct SystemRandomPlaylist {
    system: SystemDataRef,
    /// `mPaths`, `None` until the first draw (`mFirstRun`).
    paths: Option<Vec<String>>,
}

impl SystemRandomPlaylist {
    /// The videos of `system`'s games.
    pub fn video(system: SystemDataRef) -> Self {
        Self {
            system,
            paths: None,
        }
    }

    /// The game videos of the system: every game of its tree, displayed
    /// or not, with a video (local art included, as `getVideoPath`).
    fn collect(&self) -> Vec<String> {
        self.system
            .get_root_folder()
            .get_files_recursive(FileType::Game as u32, false)
            .iter()
            .map(|file| file.get_video_path())
            .filter(|path| !path.is_empty())
            .collect()
    }
}

impl VideoPlaylist for SystemRandomPlaylist {
    /// `getNextItem`: a random video of the list that exists, else the
    /// next existing one after it (wrapping); empty when none exists.
    fn next_item(&mut self) -> String {
        if self.paths.is_none() {
            self.paths = Some(self.collect());
        }
        let paths = self.paths.as_deref().unwrap_or_default();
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
                playlist.next_item(),
                format!("{}/nes/videos/a.mp4", env.roms)
            );
        }
        assert!(!playlist.rotate_on_show());

        // no video at all: nothing
        let snes = add_system(&env, "snes", &["d.nes"]);
        assert_eq!(SystemRandomPlaylist::video(snes).next_item(), "");
    }
}
