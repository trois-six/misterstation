//! Batocera's `GameScreenSaverBase` (`SystemScreenSaver.cpp`), re-implemented
//! from its behavior: what the video and slideshow screensavers draw over
//! their media.
//!
//! * the game's name and system (`SlideshowScreenSaverGameName`), or its
//!   marquee instead of the name (`ScreenSaverMarquee`);
//! * a decoration (bezel) framing the media (`ScreenSaverDecorations`:
//!   `none`, `systems`, `random`), whose `.info` file gives the viewport the
//!   media is drawn in;
//! * the date and the time (`ScreenSaverDateTime`, `ScreenSaverDateFormat`,
//!   `ScreenSaverTimeFormat`).
//!
//! Nothing here exists while these settings are off: the screensaver only
//! builds an overlay for a media item that shows one of them.

use std::fmt::Write as _;
use std::rc::Rc;

use rand::Rng;

use crate::app::file_data::FileDataRef;
use crate::app::scrapers::rapid_json::Document;
use crate::app::system_data;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::GuiComponent;
use crate::core::math::{Transform, Vec2, Vec2i};
use crate::core::paths;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font};
use crate::core::settings;
use crate::core::system_conf;
use crate::core::utils::file_system_util;

/// `DATE_TIME_UPDATE_INTERVAL`.
pub(super) const DATE_TIME_UPDATE_INTERVAL: i32 = 100;
/// `SUBTITLE_DURATION`: the game info of "start & end" shows this long at
/// the start, and before the end.
const SUBTITLE_DURATION: i32 = 4000;
/// `SUBTITLE_FADE`.
const SUBTITLE_FADE: i32 = 150;

/// `Renderer::Rect` of the viewport, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Viewport {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Viewport {
    /// The whole screen.
    pub fn screen() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: renderer::get_screen_width() as f32,
            h: renderer::get_screen_height() as f32,
        }
    }

    /// The center of the viewport.
    pub fn center(&self) -> Vec2 {
        Vec2::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether it is the whole screen (no clipping needed).
    pub fn is_screen(&self) -> bool {
        *self == Self::screen()
    }

    /// `Renderer::pushClipRect(viewport)`, skipped for the whole screen
    /// (the same pixels). Returns whether a clip was pushed.
    pub fn push_clip(&self) -> bool {
        if self.is_screen() {
            return false;
        }
        renderer::push_clip_rect(
            Vec2i::new(self.x as i32, self.y as i32),
            Vec2i::new(self.w as i32, self.h as i32),
        );
        true
    }
}

/// Batocera's `DecorationSetInfo`: a bezel set folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DecorationSet {
    pub name: String,
    /// The folder.
    pub path: String,
    /// The folder it was listed in (Batocera builds the system image path
    /// from it).
    root: String,
}

/// The bezel sets of the user and system decoration folders (Batocera's
/// `GuiMenu::getDecorationsSets` without the per-system image, computed by
/// [`decoration_image`]): sorted by name, the user's set winning over a
/// system set of the same name.
pub(super) fn list_decoration_sets() -> Vec<DecorationSet> {
    let p = paths::get();
    let mut sets = Vec::new();
    for root in [&p.user_decorations, &p.decorations] {
        if root.is_empty() || !file_system_util::is_directory(root) {
            continue;
        }
        for folder in file_system_util::get_dir_content(root, false) {
            if file_system_util::is_directory(&folder) {
                let name = folder.get(root.len() + 1..).unwrap_or_default().to_owned();
                sets.push(DecorationSet {
                    name,
                    path: folder,
                    root: root.clone(),
                });
            }
        }
    }

    // sort and remove duplicates
    sets.sort_by(|a, b| a.name.cmp(&b.name));
    sets.dedup_by(|a, b| a.name == b.name);
    sets
}

/// Whether decoration sets can exist (a decoration folder is there): the
/// screensaver menus show DECORATION SET USED then.
pub fn has_decoration_folders() -> bool {
    let p = paths::get();
    [&p.user_decorations, &p.decorations]
        .into_iter()
        .any(|root| !root.is_empty() && file_system_util::is_directory(root))
}

/// `DecorationSetInfo::imageUrl` for `system`: `<set>/systems/<system>.png`
/// for the `default*` sets, else `<set>/default.png`, if it exists.
pub(super) fn decoration_image(set: &DecorationSet, system: &str) -> String {
    if set.name.starts_with("default") {
        let system_img = format!("{}/{}/systems/{system}.png", set.root, set.name);
        if file_system_util::exists(&system_img) {
            return system_img;
        }
    }
    let img = format!("{}/default.png", set.path);
    if file_system_util::exists(&img) {
        img
    } else {
        String::new()
    }
}

/// The set `ScreenSaverDecorations` picks: `random` any; `systems` the
/// `global.bezel` set when it is a `default*` set with system images, else
/// `default`, else `default_unglazed`, else the random one.
pub(super) fn pick_decoration_set(
    sets: &[DecorationSet],
    decos: &str,
    system: &str,
    random: usize,
) -> Option<usize> {
    if sets.is_empty() {
        return None;
    }
    let mut set_id = random % sets.len();
    if decos == "systems" {
        let bezel = system_conf::get("global.bezel");
        let mut found = None;
        if bezel != "default" && bezel.starts_with("default") {
            found = sets.iter().position(|s| {
                s.name == bezel
                    && file_system_util::exists(&format!("{}/systems", s.path))
                    && !decoration_image(s, system).is_empty()
            });
        }
        let found = found
            .or_else(|| sets.iter().position(|s| s.name == "default"))
            .or_else(|| sets.iter().position(|s| s.name == "default_unglazed"));
        if let Some(i) = found {
            set_id = i;
        }
    }
    Some(set_id)
}

/// The viewport a bezel's `.info` file (`top left bottom right width
/// height`, in the bezel image's pixels) leaves for the media, the bezel
/// being fitted to the screen.
pub(super) fn info_viewport(json: &[u8], screen: (i32, i32)) -> Option<Viewport> {
    let doc = Document::parse(json);
    if doc.has_parse_error() {
        return None;
    }
    let root = doc.root();
    if !["top", "left", "bottom", "right", "width", "height"]
        .iter()
        .all(|m| root.has_member(m))
    {
        return None;
    }
    let width = root.get("width").get_int();
    let height = root.get("height").get_int();
    if width <= 0 || height <= 0 {
        return None;
    }
    let (sw, sh) = crate::core::video::adjust_picture_size((width, height), screen, false);
    let px = sw as f32 / width as f32;
    let py = sh as f32 / height as f32;
    let dx = (screen.0 - sw) as f32 / 2.0;
    let dy = (screen.1 - sh) as f32 / 2.0;
    let top = root.get("top").get_int() as f32;
    let left = root.get("left").get_int() as f32;
    let bottom = root.get("bottom").get_int() as f32;
    let right = root.get("right").get_int() as f32;
    Some(Viewport {
        x: dx + left * px,
        y: dy + top * py,
        w: (width as f32 - right - left) * px,
        h: (height as f32 - bottom - top) * py,
    })
}

/// `strftime` of the screensaver clock: `now` formatted with `format`
/// (an invalid format gives an empty text), Batocera's Korean fixes
/// applied.
pub(super) fn format_date_time(
    now: &chrono::DateTime<chrono::Local>,
    format: &str,
    language: &str,
) -> String {
    let format = match (language, format) {
        // fix Korean string
        ("ko_KR", "%A, %B %d") => "%A, %B %d일",
        ("ko_KR", "%b %d, %Y") => "%b %d일, %Y년",
        _ => format,
    };
    let mut out = String::new();
    if write!(out, "{}", now.format(format)).is_err() {
        out.clear();
    }
    out
}

/// `GameScreenSaverBase`.
pub(super) struct GameOverlay {
    marquee: Option<ImageComponent>,
    label_game: Option<TextComponent>,
    label_system: Option<TextComponent>,
    label_date: Option<TextComponent>,
    label_time: Option<TextComponent>,
    decoration: Option<ImageComponent>,
    /// `ScreenSaverDecorations == "systems"`: the decoration names the
    /// system, its label is not drawn.
    decoration_names_system: bool,
    viewport: Viewport,
    date_time_update_accumulator: i32,
    date_time_last_update: i64,
    /// `VideoScreenSaver::mTime`.
    time: i32,
    /// `VideoScreenSaver::mFade`.
    fade: f32,
}

impl GameOverlay {
    /// `GameScreenSaverBase(window)`: the date and time labels when
    /// `ScreenSaverDateTime` is on.
    pub fn new() -> Self {
        let viewport = Viewport::screen();
        let mut overlay = Self {
            marquee: None,
            label_game: None,
            label_system: None,
            label_date: None,
            label_time: None,
            decoration: None,
            decoration_names_system: false,
            viewport,
            date_time_update_accumulator: 0,
            date_time_last_update: 0,
            time: 0,
            fade: 1.0,
        };

        if settings::get_bool("ScreenSaverDateTime") {
            let ph = menu_path();
            let sz = viewport.h / 16.0;
            let margin = sz / 2.0;
            let font = Font::get(sz as i32, &ph);
            let fh = font.get_letter_height();

            let mut date = TextComponent::new();
            date.set_position(viewport.x + margin, viewport.y + margin, 0.0);
            date.set_size(viewport.w, sz * 0.66);
            date.set_horizontal_alignment(Alignment::Left);
            date.set_vertical_alignment(Alignment::Center);
            date.set_color(0xD0D0D0FF);
            date.set_glow(0x00000060, 2, Vec2::ZERO);
            date.set_font(Some(Font::get((sz * 0.66) as i32, &ph)));
            let date_height = date.get_size().y;

            let mut time = TextComponent::new();
            time.set_position(
                viewport.x + margin,
                viewport.y + margin + date_height * 1.3,
                0.0,
            );
            time.set_size(viewport.w, fh);
            time.set_horizontal_alignment(Alignment::Left);
            time.set_vertical_alignment(Alignment::Center);
            time.set_color(0xFFFFFFFF);
            time.set_glow(0x00000040, 3, Vec2::ZERO);
            time.set_font(Some(font));

            overlay.label_date = Some(date);
            overlay.label_time = Some(time);
            // the first update shows the time at once
            overlay.date_time_update_accumulator = DATE_TIME_UPDATE_INTERVAL;
        }
        overlay
    }

    /// Whether an overlay would show anything for a game (or the clock):
    /// the screensaver builds none otherwise.
    pub fn wanted(has_game: bool) -> bool {
        settings::get_bool("ScreenSaverDateTime")
            || (has_game
                && (settings::get_bool("SlideshowScreenSaverGameName")
                    || settings::get_string("ScreenSaverDecorations") != "none"))
    }

    /// `mViewport`: where the media is drawn.
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// `setGame(game)`: the decoration, then the game's marquee or name
    /// and its system. `sets` are the decoration sets, listed on first use
    /// and kept for the screensaver session.
    pub fn set_game(&mut self, game: Option<&FileDataRef>, sets: &mut Option<Vec<DecorationSet>>) {
        self.label_game = None;
        self.label_system = None;
        self.marquee = None;
        self.decoration = None;

        let Some(game) = game else {
            return;
        };

        self.viewport = Viewport::screen();
        let screen = (renderer::get_screen_width(), renderer::get_screen_height());

        let decos = settings::get_string("ScreenSaverDecorations");
        self.decoration_names_system = decos == "systems";
        if decos != "none" && !uses_omx_player() {
            let sets = sets.get_or_insert_with(list_decoration_sets);
            let system = game.get_system().get_name().to_owned();
            let random = system_data::with_urng(|rng| rng.random::<u32>()) as usize;
            if let Some(set) = pick_decoration_set(sets, &decos, &system, random) {
                let image = decoration_image(&sets[set], &system);
                if !image.is_empty() {
                    let info_file = image.replace(".png", ".info");
                    if let Ok(json) = std::fs::read(&info_file) {
                        if let Some(viewport) = info_viewport(&json, screen) {
                            self.viewport = viewport;
                        }
                    }

                    if screen.1 <= screen.0 {
                        // not on a vertical screen
                        let mut decoration = ImageComponent::new_ex(true, false);
                        decoration.set_image(&image, false);
                        decoration.set_origin(0.5, 0.5);
                        decoration.set_position(screen.0 as f32 / 2.0, screen.1 as f32 / 2.0, 0.0);
                        let proportion = if screen.1 == 0 {
                            1.0
                        } else {
                            screen.0 as f32 / screen.1 as f32
                        };
                        decoration.set_max_size(screen.0 as f32 * proportion, screen.1 as f32);
                        self.decoration = Some(decoration);
                    }
                }
            }
        }

        if !settings::get_bool("SlideshowScreenSaverGameName") {
            return;
        }

        let vp = self.viewport;
        if settings::get_bool("ScreenSaverMarquee") {
            let marquee_path = game.get_marquee_path();
            if !marquee_path.is_empty() && file_system_util::exists(&marquee_path) {
                let mut marquee = ImageComponent::new_ex(true, false);
                marquee.set_image(&marquee_path, false);
                marquee.set_origin(0.5, 0.5);
                marquee.set_position(vp.x + vp.w * 0.50, vp.y + vp.h * 0.16, 0.0);
                marquee.set_max_size(vp.w * 0.40, vp.h * 0.22);
                self.marquee = Some(marquee);
            }
        }

        let ph = menu_path();
        let sz = vp.h / 16.0;
        let font = Font::get(sz as i32, &ph);

        let h = (vp.h / 4.0) as i32 as f32;
        let fh = font.get_letter_height() as i32 as f32;

        let mut label_game = TextComponent::new();
        label_game.set_position(vp.x, vp.y + vp.h - h - fh / 2.0, 0.0);
        label_game.set_size(vp.w, h - fh / 2.0);
        label_game.set_horizontal_alignment(Alignment::Center);
        label_game.set_vertical_alignment(Alignment::Center);
        label_game.set_color(0xFFFFFFFF);
        label_game.set_glow(0x00000040, 3, Vec2::ZERO);
        label_game.set_font(Some(font));
        label_game.set_text(&game.get_name());
        self.label_game = Some(label_game);

        let mut label_system = TextComponent::new();
        label_system.set_position(vp.x, vp.y + vp.h - h + fh / 2.0, 0.0);
        label_system.set_size(vp.w, h + fh / 2.0);
        label_system.set_horizontal_alignment(Alignment::Center);
        label_system.set_vertical_alignment(Alignment::Center);
        label_system.set_color(0xD0D0D0FF);
        label_system.set_glow(0x00000060, 2, Vec2::ZERO);
        label_system.set_font(Some(Font::get((sz * 0.66) as i32, &ph)));
        label_system.set_text(game.get_system().get_full_name());
        self.label_system = Some(label_system);
    }

    /// `GameScreenSaverBase::update`: the clock, refreshed when the second
    /// changes. Returns the milliseconds until the next second when the
    /// clock is shown (the screensaver wakes the loop then).
    pub fn update(&mut self, delta_time: i32) -> Option<i32> {
        if self.label_date.is_none() {
            return None;
        }
        self.date_time_update_accumulator += delta_time;
        if self.date_time_update_accumulator >= DATE_TIME_UPDATE_INTERVAL {
            self.date_time_update_accumulator %= DATE_TIME_UPDATE_INTERVAL;

            let now = chrono::Local::now();
            if now.timestamp() != self.date_time_last_update {
                self.date_time_last_update = now.timestamp();

                let language = system_conf::get("system.language");
                let date = format_date_time(
                    &now,
                    &settings::get_string("ScreenSaverDateFormat"),
                    &language,
                );
                let time = format_date_time(
                    &now,
                    &settings::get_string("ScreenSaverTimeFormat"),
                    &language,
                );
                if let Some(l) = &mut self.label_date {
                    l.set_text(&date);
                }
                if let Some(l) = &mut self.label_time {
                    l.set_text(&time);
                }
            }
        }
        let into_second = chrono::Local::now().timestamp_subsec_millis() as i32;
        Some((1000 - into_second).max(1))
    }

    /// `VideoScreenSaver::update`: the "start & end" game info fades.
    pub fn update_video(&mut self, delta_time: i32) {
        if settings::get_string("ScreenSaverGameInfo") == "start & end" {
            let duration = SUBTITLE_DURATION;
            let end = settings::get_int("ScreenSaverSwapVideoTimeout") - duration;

            if self.time >= duration - SUBTITLE_FADE && self.time < duration {
                self.fade -= delta_time as f32 / SUBTITLE_FADE as f32;
                if self.fade < 0.0 {
                    self.fade = 0.0;
                }
            } else if self.time >= end - SUBTITLE_FADE && self.time < end {
                self.fade += delta_time as f32 / SUBTITLE_FADE as f32;
                if self.fade > 1.0 {
                    self.fade = 1.0;
                }
            } else if self.time > duration && self.time < end - SUBTITLE_FADE {
                self.fade = 0.0;
            }
        }
        self.time += delta_time;
    }

    /// The game info's fade of a video (`mFade`).
    pub fn fade(&self) -> f32 {
        self.fade
    }

    /// Draws the overlay: the game info at `info_opacity` (`None`: not
    /// drawn), the decoration at `opacity`, the clock opaque.
    pub fn render(&mut self, opacity: u8, info_opacity: Option<u8>) {
        let t = Transform::IDENTITY;
        if let Some(info) = info_opacity {
            if let Some(marquee) = &mut self.marquee {
                marquee.set_opacity(info);
                marquee.render(&t);
            } else if let Some(label) = &mut self.label_game {
                label.set_opacity(info);
                label.render(&t);
            }

            if self.decoration.is_none() || !self.decoration_names_system {
                if let Some(label) = &mut self.label_system {
                    label.set_opacity(info);
                    label.render(&t);
                }
            }
        }

        if let Some(decoration) = &mut self.decoration {
            decoration.set_opacity(opacity);
            decoration.render(&t);
        }

        for label in [&mut self.label_date, &mut self.label_time]
            .into_iter()
            .flatten()
        {
            label.set_opacity(255);
            label.render(&t);
        }
    }

    /// The game name label's text (tests).
    #[cfg(test)]
    pub fn game_text(&self) -> Option<&str> {
        self.label_game.as_ref().map(|l| l.text())
    }

    /// The system label's text (tests).
    #[cfg(test)]
    pub fn system_text(&self) -> Option<&str> {
        self.label_system.as_ref().map(|l| l.text())
    }

    /// The clock's texts (tests).
    #[cfg(test)]
    pub fn date_time_texts(&self) -> Option<(&str, &str)> {
        Some((
            self.label_date.as_ref()?.text(),
            self.label_time.as_ref()?.text(),
        ))
    }

    /// Whether the marquee replaces the game name (tests).
    #[cfg(test)]
    pub fn has_marquee(&self) -> bool {
        self.marquee.is_some()
    }

    /// Whether a decoration is drawn (tests).
    #[cfg(test)]
    pub fn has_decoration(&self) -> bool {
        self.decoration.is_some()
    }
}

/// `ThemeData::getMenuTheme()->Text.font->getPath()`.
fn menu_path() -> String {
    let font: Rc<Font> = menu_theme().text_font();
    font.get_path().to_owned()
}

/// The screensaver plays through omxplayer, which draws the game info from
/// the subtitle file itself (Batocera's `ScreenSaverOmxPlayer` branches).
pub(super) fn uses_omx_player() -> bool {
    cfg!(feature = "omxplayer") && settings::get_bool("ScreenSaverOmxPlayer")
}
