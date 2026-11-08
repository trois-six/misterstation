//! Image playlists of batocera themes: what an `ImageComponent` shows in
//! turn when its path is a `.m3u` list of images (Batocera's
//! `M3uPlaylist`), an animated `.gif` / `.apng` (Batocera's
//! `AnimatedGifPlaylist`, see `resources::animated_image`) or a list its
//! owner gives ([`ImagePlaylist`]: the system view's `{random:...}` image
//! extras, `app::system_random_playlist`).
//!
//! Re-implemented from Batocera's behavior. A playlist advances only while
//! its image is drawn: each step asks the main loop for the frame of the
//! next one (`power_saver::wake_in`); a hidden image decodes, loads and
//! wakes nothing.

use std::rc::Rc;

use crate::core::power_saver;
use crate::core::resources::animated_image::AnimatedImage;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::utils::file_system_util;

/// Batocera's default `.m3u` delay between two images, in ms (also
/// `IPlaylist::getDelay`'s).
pub const M3U_DEFAULT_DELAY_MS: i32 = 10000;

/// Batocera's `IPlaylist` as images use it: the images a list gives in
/// turn.
pub trait ImagePlaylist: std::fmt::Debug {
    /// `getNextItem`: the next image, empty when there is none.
    fn next_item(&mut self) -> String;

    /// `getDelay`: the time each image is shown, in ms.
    fn delay(&self) -> i32 {
        M3U_DEFAULT_DELAY_MS
    }

    /// `getRotateOnShow`: a new image each time the image is shown.
    fn rotate_on_show(&self) -> bool {
        false
    }

    /// Whether the image keeps the textures of the images shown, so the
    /// next round doesn't read them again (Batocera's `mPlaylistCache`):
    /// true for lists that cycle; a list drawing at random among a
    /// system's games would keep one more texture every delay.
    fn caches_textures(&self) -> bool {
        true
    }
}

/// Batocera's `M3uPlaylist`: the images of a `.m3u` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct M3uPlaylist {
    paths: Vec<String>,
    previous: Option<usize>,
    random: bool,
    rotate_on_show: bool,
    delay: i32,
}

impl M3uPlaylist {
    /// Reads the playlist `file`: one image per line, relative to the
    /// file's folder, kept if it exists; `#` lines are directives
    /// (`#RANDOM`, `#RESETONSHOW`, `#EXT-X-TARGETDURATION:<ms>`; `##`
    /// lines are comments), `;` and `//` lines comments.
    ///
    /// Batocera bug fixed: Batocera always picks the images at random
    /// (`mUseRandom` starts true), which leaves `#RANDOM` without effect;
    /// they are shown in order unless the file says `#RANDOM`.
    pub fn parse(file: &str) -> Self {
        let mut list = M3uPlaylist {
            paths: Vec::new(),
            previous: None,
            random: false,
            rotate_on_show: false,
            delay: M3U_DEFAULT_DELAY_MS,
        };
        let Ok(text) = std::fs::read_to_string(file) else {
            return list;
        };
        let directory = file_system_util::get_parent(file);
        for line in text.split(['\r', '\n']) {
            if line.is_empty() {
                continue;
            }
            if let Some(directive) = line.strip_prefix('#') {
                if directive.starts_with('#') {
                    continue;
                }
                if directive == "RANDOM" {
                    list.random = true;
                } else if directive == "RESETONSHOW" {
                    list.rotate_on_show = true;
                } else if let Some(ms) = directive.strip_prefix("EXT-X-TARGETDURATION:") {
                    let delay = atoi(ms);
                    if delay > 0 {
                        list.delay = delay;
                    }
                }
                continue;
            }
            if line.starts_with(';') || line.starts_with("//") {
                continue;
            }
            let relative;
            let mut name = line;
            if !line.starts_with(['.', '/', '\\']) && !line.contains(':') {
                relative = format!("./{line}");
                name = &relative;
            }
            let path = file_system_util::resolve_relative_path(name, &directory, false, true);
            if file_system_util::exists(&path) {
                list.paths.push(path);
            }
        }
        list
    }

    /// `getNextItem`: the next image (in order or at random, never the
    /// same twice in a row when it can help it); empty when the list is
    /// empty (Batocera bug fixed: its random draw is undefined then).
    pub fn next_item(&mut self) -> String {
        let n = self.paths.len();
        if n == 0 {
            return String::new();
        }
        let idx = if self.random {
            let mut idx = rand::random_range(0..n);
            if Some(idx) == self.previous {
                idx = rand::random_range(0..n);
            }
            idx
        } else {
            self.previous
                .map_or(0, |p| if p + 1 >= n { 0 } else { p + 1 })
        };
        self.previous = Some(idx);
        self.paths[idx].clone()
    }

    /// `getDelay`, in ms.
    pub fn delay(&self) -> i32 {
        self.delay
    }

    /// `getRotateOnShow`: a new image each time the image is shown.
    pub fn rotate_on_show(&self) -> bool {
        self.rotate_on_show
    }

    /// The images listed.
    pub fn paths(&self) -> &[String] {
        &self.paths
    }
}

impl ImagePlaylist for M3uPlaylist {
    fn next_item(&mut self) -> String {
        M3uPlaylist::next_item(self)
    }

    fn delay(&self) -> i32 {
        M3uPlaylist::delay(self)
    }

    fn rotate_on_show(&self) -> bool {
        M3uPlaylist::rotate_on_show(self)
    }
}

/// C's `atoi`: leading blanks, a sign, the digits up to the first other
/// character; 0 when there are none.
fn atoi(s: &str) -> i32 {
    let s = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    for b in digits.bytes().take_while(u8::is_ascii_digit) {
        v = (v * 10 + i64::from(b - b'0')).min(i64::from(i32::MAX) + 1);
    }
    let v = if neg { -v } else { v };
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// What an image shows in turn.
#[derive(Debug)]
pub enum Playlist {
    /// An animated `.gif` / `.apng` (its path).
    Animated(String, Box<AnimatedImage>),
    /// A list of images: a `.m3u` file (its path) or a list given by the
    /// image's owner (the theme's path, such as `{random:fanart}`).
    M3u(String, Box<M3uState>),
}

/// The state of a list of images shown by an image.
#[derive(Debug)]
pub struct M3uState {
    pub list: Box<dyn ImagePlaylist>,
    /// `mPlaylistTimer`.
    timer: i32,
    /// `mPlaylistCache`: the textures of the images already shown, kept
    /// so the next round doesn't read them again (their pixels stay
    /// subject to `MaxVRAM`).
    cache: Vec<(String, Rc<TextureResource>)>,
    drawn: bool,
    scheduled: bool,
}

impl M3uState {
    pub fn new(list: Box<dyn ImagePlaylist>) -> Self {
        M3uState {
            list,
            timer: 0,
            cache: Vec::new(),
            drawn: false,
            scheduled: false,
        }
    }

    /// The texture of `path` if it was shown before.
    pub fn cached(&self, path: &str) -> Option<Rc<TextureResource>> {
        self.cache
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, t)| t.clone())
    }

    /// Keeps the texture of `path` (when the list caches textures).
    pub fn cache(&mut self, path: &str, texture: Rc<TextureResource>) {
        if self.list.caches_textures() && self.cached(path).is_none() {
            self.cache.push((path.to_owned(), texture));
        }
    }

    /// The image was drawn: the main loop is woken at the next change if
    /// the playlist was not running.
    pub fn on_draw(&mut self) {
        self.drawn = true;
        if !self.scheduled {
            self.scheduled = true;
            power_saver::wake_in(self.list.delay() - self.timer);
        }
    }

    /// Advances the time while the image is drawn; the next image to show
    /// when the delay is over.
    pub fn update(&mut self, delta_time: i32) -> Option<String> {
        if !std::mem::take(&mut self.drawn) {
            self.scheduled = false;
            return None;
        }
        self.timer += delta_time.max(0);
        let mut next = None;
        if self.timer >= self.list.delay() {
            let item = self.list.next_item();
            if !item.is_empty() {
                next = Some(item);
            }
            self.timer = 0;
        }
        self.scheduled = true;
        power_saver::wake_in(self.list.delay() - self.timer);
        next
    }

    /// `onShow`: the time restarts.
    pub fn reset_timer(&mut self) {
        self.timer = 0;
    }
}

impl Playlist {
    /// The path the playlist was made from.
    pub fn path(&self) -> &str {
        match self {
            Playlist::Animated(p, _) | Playlist::M3u(p, _) => p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_lock;

    fn write(dir: &std::path::Path, name: &str, text: &str) -> String {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn atoi_like_c() {
        assert_eq!(atoi("250"), 250);
        assert_eq!(atoi("  42ms"), 42);
        assert_eq!(atoi("-3"), -3);
        assert_eq!(atoi("x"), 0);
        assert_eq!(atoi(""), 0);
    }

    #[test]
    fn parses_carbon_s_test_playlist() {
        let _g = test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        for f in ["neogeo.jpg", "nes.jpg", "psx.jpg"] {
            write(dir.path(), f, "x");
        }
        let m3u = write(
            dir.path(),
            "test.m3u",
            "#EXTM3U\r\n#EXT-X-TARGETDURATION:250\r\n;#RESETONSHOW\r\n;#RANDOM\r\nneogeo.jpg\r\nnes.jpg\r\nps2.jpg\r\npsx.jpg\r\n",
        );
        let mut list = M3uPlaylist::parse(&m3u);
        assert_eq!(list.delay(), 250);
        assert!(!list.rotate_on_show());
        // the missing ps2.jpg is left out
        let d = dir.path().to_string_lossy().into_owned();
        assert_eq!(
            list.paths(),
            [
                format!("{d}/neogeo.jpg"),
                format!("{d}/nes.jpg"),
                format!("{d}/psx.jpg")
            ]
        );
        // in order, looping
        let items: Vec<_> = (0..4).map(|_| list.next_item()).collect();
        assert_eq!(items[0], list.paths()[0]);
        assert_eq!(items[2], list.paths()[2]);
        assert_eq!(items[3], list.paths()[0]);
    }

    #[test]
    fn directives_and_comments() {
        let _g = test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let a = write(dir.path(), "a.png", "x");
        write(dir.path(), "b.png", "x");
        let m3u = write(
            dir.path(),
            "l.m3u",
            &format!(
                "#RANDOM\n#RESETONSHOW\n##RANDOM\n//b.png\n; b.png\n{a}\n./b.png\n#EXT-X-TARGETDURATION:0\n"
            ),
        );
        let mut list = M3uPlaylist::parse(&m3u);
        assert!(list.random);
        assert!(list.rotate_on_show());
        assert_eq!(list.delay(), M3U_DEFAULT_DELAY_MS);
        assert_eq!(list.paths().len(), 2);
        assert_eq!(list.paths()[0], a);
        // random, never twice the same when the redraw differs
        for _ in 0..20 {
            let item = list.next_item();
            assert!(list.paths().contains(&item));
        }
        // an empty or missing list gives nothing
        let mut empty = M3uPlaylist::parse(&format!("{}/missing.m3u", dir.path().display()));
        assert_eq!(empty.next_item(), "");
    }

    #[test]
    fn m3u_state_advances_only_while_drawn() {
        let _g = test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.png", "x");
        write(dir.path(), "b.png", "x");
        let m3u = write(
            dir.path(),
            "l.m3u",
            "#EXT-X-TARGETDURATION:100\na.png\nb.png\n",
        );
        let mut list = M3uPlaylist::parse(&m3u);
        let first = list.next_item();
        assert!(first.ends_with("a.png"));
        let mut s = M3uState::new(Box::new(list));
        assert_eq!(s.update(1000), None);
        s.on_draw();
        assert_eq!(s.update(99), None);
        s.on_draw();
        assert!(s.update(1).unwrap().ends_with("b.png"));
        s.on_draw();
        assert!(s.update(100).unwrap().ends_with("a.png"));
    }
}
