//! What Batocera's `VideoComponent` and `VideoVlcComponent` add for the
//! `batocera` theme dialect (re-implemented from Batocera's behavior): the
//! `video` theme extras and themed children (`ThemeData::makeExtras`,
//! `createExtraComponent`), their shared properties, bindings
//! (`getProperty` / `setProperty`: `path`, `enabled`...) and storyboards,
//! and the playlists a system view gives them (`setPlaylist`: `{random}`
//! and `.m3u` paths).
//!
//! A RetroPie theme never reaches this: its `video` extras are not created
//! (ES's `makeExtras` only makes images and texts), and its videos hold no
//! [`ThemeExt`]. Registering the type costs a function pointer; a player
//! is created only for a theme that has `video` extras, and opens its
//! media only once shown (in the system view: the selected system's).

use std::rc::Rc;

use super::{StoryboardState, VideoBase, VideoComponent};
use crate::core::components::image_playlist::M3uPlaylist;
use crate::core::components::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{self, ComponentRef, GuiComponent};
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::theme_data::{ThemeData, ThemeElement};
use crate::core::utils::file_system_util;

/// Batocera's `IPlaylist` as a video uses it: the videos an extra plays in
/// turn (`getNextItem`, `getRotateOnShow`).
pub trait VideoPlaylist {
    /// `getNextItem`: the next video, empty when there is none.
    fn next_item(&mut self) -> String;

    /// `getRotateOnShow`: a new video each time the component shows.
    fn rotate_on_show(&self) -> bool {
        false
    }
}

/// Batocera's `M3uPlaylist` for a video: the `.m3u` file is read when its
/// first video is asked for (Batocera reads it with the theme, for every
/// system).
#[derive(Debug)]
pub struct M3uVideoPlaylist {
    path: String,
    list: Option<M3uPlaylist>,
}

impl M3uVideoPlaylist {
    pub fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            list: None,
        }
    }
}

impl VideoPlaylist for M3uVideoPlaylist {
    fn next_item(&mut self) -> String {
        self.list
            .get_or_insert_with(|| M3uPlaylist::parse(&self.path))
            .next_item()
    }

    fn rotate_on_show(&self) -> bool {
        self.list.as_ref().is_some_and(M3uPlaylist::rotate_on_show)
    }
}

impl VideoBase {
    /// `VideoComponent::onShow`'s playlist part: the playlist's first video
    /// the first time (Batocera's `setPlaylist`: else the `default` video;
    /// the `.m3u` file itself is not played), then a new one at each show
    /// when the list rotates on show.
    pub(crate) fn playlist_on_show(&mut self) {
        let Some(playlist) = self.playlist.as_mut() else {
            return;
        };
        if self.playlist_pending {
            self.playlist_pending = false;
            let next = playlist.next_item();
            if !next.is_empty() {
                self.set_video(&next);
            } else if !self.config.default_video_path.is_empty() {
                self.set_default_video();
            } else {
                self.set_video("");
            }
            return;
        }
        if !self.showing && !self.video_path.is_empty() && playlist.rotate_on_show() {
            let next = playlist.next_item();
            if !next.is_empty() {
                self.set_video(&next);
            }
        }
    }
}

impl VideoComponent {
    /// Batocera's `setPlaylist`. The first video is taken when the
    /// component first shows (now if it shows).
    pub fn set_playlist(&mut self, playlist: Option<Box<dyn VideoPlaylist>>) {
        self.v.playlist_pending = playlist.is_some();
        self.v.playlist = playlist;
        if self.v.showing {
            self.v.playlist_on_show();
        }
    }

    /// Batocera's `mThemedPath`: the theme's `path` (as written for a
    /// binding or `{random}`), else its `default`.
    pub fn themed_path(&self) -> &str {
        &self.v.themed_path
    }

    /// Batocera's `getValue`: the video's path while one plays, else
    /// empty.
    pub fn value(&self) -> &str {
        if self.v.playing_video_path.is_empty() {
            ""
        } else {
            &self.v.video_path
        }
    }

    /// Whether the selected storyboard is the default one (Batocera's
    /// `hasStoryBoard("", true)`).
    fn has_default_storyboard(&self) -> bool {
        self.ext
            .as_ref()
            .and_then(|e| e.animator.as_ref())
            .is_some_and(|a| a.name().is_empty())
    }

    /// `render` with Batocera's state: the screen offset and scale origin,
    /// `clipRect`, the themed children; the default storyboard starts with
    /// a delayed video (`VideoVlcComponent::startVideo`).
    pub(super) fn render_batocera(&mut self, parent_trans: &Transform) {
        if !self.v.is_visible() {
            return;
        }
        let size = self.v.base.size();
        let ext = self.ext.as_ref().expect("batocera");
        self.v.storyboard = storyboard_state(ext);
        let pre = ext.pre_transform(parent_trans, size, self.v.base.scale);
        let clipped = ext.begin_clip();
        let delayed = self.v.start_delayed;
        self.player.render(&mut self.v, &pre);
        if clipped {
            renderer::pop_clip_rect();
        }
        if delayed
            && !self.v.start_delayed
            && self.v.config.start_delay > 0
            && self.has_default_storyboard()
        {
            theme_ext::start_storyboard(self);
        }
        if let Some(ext) = &self.ext {
            let trans = pre * self.v.get_transform();
            theme_ext::render_children(ext, &trans, size);
        }
    }

    /// `onShow`'s Batocera part: the storyboard starts, unless the video
    /// is delayed (`VideoVlcComponent::onShow`: it starts with the video).
    pub(super) fn ext_on_show(&mut self) {
        theme_ext::on_show(self);
        if self.v.config.start_delay > 0 && self.has_default_storyboard() {
            theme_ext::pause_storyboard(self);
        }
    }

    /// `update`'s Batocera part: the storyboard and the themed children.
    pub(super) fn ext_update(&mut self, delta_time: i32) {
        theme_ext::update_storyboard(self, delta_time);
        if let Some(ext) = &self.ext {
            theme_ext::update_children(ext, delta_time);
        }
    }
}

/// What the selected storyboard animates (read by the fade-in and the
/// snapshot, see [`StoryboardState`]).
fn storyboard_state(ext: &ThemeExt) -> StoryboardState {
    let Some(animator) = ext.animator.as_ref() else {
        return StoryboardState::default();
    };
    let has = |property: &str| {
        animator
            .storyboard()
            .animations
            .iter()
            .any(|a| a.property == property)
    };
    let running = animator.is_running();
    StoryboardState {
        has: true,
        has_scale: has("scale"),
        opacity_running: running && has("opacity"),
        scale_running: running && has("scale"),
    }
}

impl Themed for VideoComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.ext.as_deref()
    }

    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        &mut self.ext
    }

    fn theme_type(&self) -> &'static str {
        "video"
    }

    fn get_property(&self, name: &str) -> Option<PropValue> {
        let scale = self.v.base.parent_size_or_screen();
        Some(match name {
            "path" => PropValue::Str(self.v.video_path.clone()),
            "enabled" => PropValue::Bool(self.v.enabled),
            "size" | "maxSize" | "minSize" => PropValue::Pair(self.v.base.size() / scale),
            "color" => PropValue::Color(self.v.color_shift),
            "roundCorners" => PropValue::Float(self.v.round_corners),
            "saturation" => PropValue::Float(self.v.saturation),
            _ => return theme_ext::get_shared_property(self, name),
        })
    }

    fn set_property(&mut self, name: &str, value: &PropValue) {
        let scale = self.v.base.parent_size_or_screen();
        match (name, value) {
            ("path", PropValue::Str(s)) => {
                // Batocera checks the bound file (a game's or system's
                // media path) before playing it
                if !s.is_empty() && file_system_util::exists(s) {
                    self.v.set_video(s);
                } else {
                    self.v.set_default_video();
                }
                self.v.themed_path = self.v.video_path.clone();
            }
            ("enabled", PropValue::Bool(enabled)) => {
                self.v.enabled = *enabled;
                self.v.video_path.clear();
                self.v.playing_video_path.clear();
                self.v.start_delayed = false;
                if *enabled {
                    if !self.v.themed_path.starts_with('{') {
                        let path = self.v.themed_path.clone();
                        self.v.set_video(&path);
                    }
                } else {
                    self.player.stop_video(&mut self.v);
                }
            }
            ("maxSize", PropValue::Pair(v)) => self.set_max_size_v(*v * scale),
            ("minSize", PropValue::Pair(v)) => {
                let s = *v * scale;
                self.set_min_size(s.x, s.y);
            }
            ("color", PropValue::Color(c)) => self.v.color_shift = *c,
            ("roundCorners", PropValue::Float(f)) => self.set_round_corners(*f),
            ("saturation", PropValue::Float(f)) => self.v.set_saturation(*f),
            _ => theme_ext::set_shared_property(self, name, value),
        }
    }

    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        self.v
            .apply_element(self.player.as_mut(), theme, elem, properties, scale);
    }
}

/// The `"video"` component of `ThemeData::makeExtras` and
/// `createExtraComponent` (`new VideoVlcComponent(window)`).
fn make_extra() -> ComponentRef {
    gui_component::make(crate::core::video::create_extra_video_component())
}

/// Registers [`VideoComponent`] as the `batocera` dialect's `video`
/// element (extras, themed children). Called by
/// `components::register_theme_extras`.
pub fn register_theme_extra() {
    theme_ext::register_kind::<VideoComponent>("video", make_extra);
}

#[cfg(test)]
mod tests;
