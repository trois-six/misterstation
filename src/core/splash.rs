//! Batocera's `Splash`: the themable loading screen (startup, theme
//! reloads) and the per-game launch splash. Re-implemented from Batocera's
//! behavior; not part of RetroPie ES.
//!
//! A theme set opts in with a `splash.xml` (loading screen) or
//! `gamesplash.xml` (launch splash) at its root, holding a `splash` view:
//!
//! * `<image name="background">`: the picture (`path` may replace the
//!   default one), themed with every property but the path;
//! * `<text name="label">`: the progress text, themed with every property
//!   but the text;
//! * `<splash name="splash">` `backgroundColor`: the screen's color;
//! * `<image name="progressbar">` / `<image name="progressbar:active">`:
//!   the progress bar's track and fill;
//! * `extra="true"` elements, drawn below the picture (z-index under 5),
//!   between the picture and the bar (5 to 10) or on top (10 and more).
//!
//! When to use it is decided by `window::render_loading_screen`: with a
//! RetroPie theme set (no `splash.xml`) and no `AlternateSplashScreen`,
//! the loading screen stays ES's own, pixel for pixel.
//!
//! Without a theme file, the layout is Batocera's built-in one: the picture
//! covers the screen (loading screen) or sits in a box at the center (launch
//! splash), the text is white and centered under it, the bar a red
//! gradient on a grey track.
//!
//! Not rendered (no support in ES's components): Batocera's text glow,
//! rounded corners, linear smoothing and `{game:...}` bindings.
//!
//! Cost: nothing until a splash is shown; a shown splash holds its picture
//! texture and, when themed, the parsed theme file, until it is closed.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::components::image_component::ImageComponent;
use super::components::text_component::TextComponent;
use super::gui_component::{ComponentRef, GuiComponent};
use super::math::Transform;
use super::renderer;
use super::resources::font::{Alignment, Font, font_size_medium};
use super::resources::resource_manager;
use super::settings;
use super::theme_data::{ThemeData, theme_flags};
use super::utils::file_system_util as fs;

/// `DEFAULT_SPLASH_IMAGE` (Batocera's `:/logo.png` is not bundled: the
/// loading screen's picture, MiSTerStation's logo, is used).
pub const DEFAULT_SPLASH_IMAGE: &str = ":/splash.svg";

/// The theme view holding the splash elements.
const VIEW: &str = "splash";

/// `class Splash`.
pub struct Splash {
    background: ImageComponent,
    text: TextComponent,
    percent: f32,

    /// `mInactiveProgressbar`.
    inactive_progressbar: BarPart,
    /// `mActiveProgressbar`.
    active_progressbar: BarPart,

    background_color: u32,

    extras: Vec<ComponentRef>,
}

/// A part of the progress bar: a horizontal gradient, or a themed picture
/// tinted with it (Batocera always draws a tinted white picture).
struct BarPart {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: u32,
    color_end: u32,
    image: Option<ImageComponent>,
}

impl BarPart {
    /// The part with Batocera's geometry and the given colors.
    fn new(color: u32, color_end: u32) -> Self {
        let sw = renderer::get_screen_width() as f32;
        let sh = renderer::get_screen_height() as f32;
        let base_height = 0.036f32;

        Self {
            w: sw / 2.0,
            h: sh * base_height,
            x: sw / 2.0 - sw / 4.0,
            y: sh - (sh * 3.0 * base_height),
            color,
            color_end,
            image: None,
        }
    }

    /// `applyTheme(theme, "splash", element, ALL)`: the element's `pos`,
    /// `size`, `color`, `colorEnd` and `path`, if the theme has it.
    fn apply(&mut self, theme: &ThemeData, element: &str) {
        let Some(e) = theme.get_element(VIEW, element, "image") else {
            return;
        };
        let sw = renderer::get_screen_width() as f32;
        let sh = renderer::get_screen_height() as f32;
        if e.has("pos") {
            let p = e.get_vec2("pos");
            (self.x, self.y) = (p.x * sw, p.y * sh);
        }
        if e.has("size") {
            let s = e.get_vec2("size");
            (self.w, self.h) = (s.x * sw, s.y * sh);
        }
        if e.has("color") {
            self.color = e.get_uint("color");
            self.color_end = self.color;
        }
        if e.has("colorEnd") {
            self.color_end = e.get_uint("colorEnd");
        }
        if e.has("path") {
            let mut image = ImageComponent::new_ex(true, false);
            image.set_image(e.get_string("path"), false);
            self.image = Some(image);
        }
    }

    /// Lays out and tints the themed picture, once themed.
    fn finish(mut self) -> Self {
        if let Some(image) = &mut self.image {
            image.set_position(self.x, self.y, 0.0);
            image.set_resize(self.w, self.h);
            image.set_color_shift(self.color);
            image.set_color_shift_end(self.color_end);
            image.set_color_gradient_horizontal(true);
        }
        self
    }

    /// Draws the part's first `fraction` (0 to 1).
    fn render(&mut self, trans: &Transform, alpha: u8, fraction: f32) {
        if let Some(image) = &mut self.image {
            image.set_opacity(alpha);
            image.set_resize(self.w * fraction, self.h);
            image.render(trans);
            return;
        }
        renderer::draw_rect(
            self.x,
            self.y,
            self.w * fraction,
            self.h,
            scale_alpha(self.color, alpha),
            scale_alpha(self.color_end, alpha),
        );
    }
}

/// `getCustomSplashScreenImage`: the `AlternateSplashScreen` picture when it
/// exists, else the default one.
pub fn custom_splash_screen_image() -> String {
    let alternate = alternate_splash_screen();
    if !alternate.is_empty() && fs::exists(&alternate) {
        return alternate;
    }
    DEFAULT_SPLASH_IMAGE.to_owned()
}

/// The `AlternateSplashScreen` setting (`--splash-image`).
fn alternate_splash_screen() -> String {
    settings::get_string("AlternateSplashScreen")
}

/// The splash file of the selected theme set (`splash.xml` for the loading
/// screen, `gamesplash.xml` for the launch splash), if it has one.
pub fn theme_splash_file(full_screen_background: bool) -> Option<String> {
    let sets = ThemeData::get_theme_sets();
    let set = sets.get(&settings::get_string("ThemeSet"))?;
    let path = set.path.clone()
        + if full_screen_background {
            "/splash.xml"
        } else {
            "/gamesplash.xml"
        };
    fs::exists(&path).then_some(path)
}

/// Whether the loading screen is Batocera's splash: on a Batocera
/// installation (Batocera always shows it: start-up, UPDATE GAMELISTS and
/// the other reloads, with MiSTerStation's picture), when the theme set
/// has a `splash.xml`, or when `AlternateSplashScreen` names an existing
/// picture. Otherwise it is ES's loading screen.
pub fn loading_screen_is_themed() -> bool {
    if super::installation::is_batocera() || theme_splash_file(true).is_some() {
        return true;
    }
    let alternate = alternate_splash_screen();
    !alternate.is_empty() && fs::exists(&alternate)
}

impl Splash {
    /// `Splash(window, image, fullScreenBackGround = true)`.
    pub fn new(image: &str, full_screen_background: bool) -> Self {
        let sw = renderer::get_screen_width() as f32;
        let sh = renderer::get_screen_height() as f32;

        let mut background_color = 0x000000FF;

        // Theme
        let mut theme = ThemeData::new();
        if let Some(path) = theme_splash_file(full_screen_background) {
            // Batocera ignores the errors of the splash theme
            if let Err(e) = theme.load_file(&BTreeMap::new(), &path) {
                log::warn!("Splash: {}", e.what());
            }
        }
        let theme = Rc::new(theme);

        // Background image
        let mut image_path = image.to_owned();

        let background_theme = theme.get_element(VIEW, "background", "image");
        if let Some(e) = background_theme
            && e.has("path")
            && resource_manager::file_exists(e.get_string("path"))
        {
            image_path = e.get_string("path").to_owned();
        }

        let mut background = ImageComponent::new_ex(true, false);
        background.set_origin(0.5, 0.5);
        if full_screen_background {
            background.set_position(sw / 2.0, sh / 2.0, 0.0);

            if background_theme.is_some() {
                background.set_max_size(sw, sh);
            } else {
                background.set_min_size(sw, sh);
            }
        } else {
            background.set_position(sw * 0.5, sh * 0.42, 0.0);
            background.set_max_size(sw * 0.71, sh * 0.55);
        }

        // Label
        let font = Font::get(font_size_medium() as i32, Font::get_default_path());

        let mut text = TextComponent::new();
        text.set_color(0xFFFFFFFF);
        text.set_horizontal_alignment(Alignment::Center);
        text.set_font(Some(font.clone()));
        text.set_position(
            0.0,
            sh * if full_screen_background { 0.78 } else { 0.835 },
            0.0,
        );
        text.set_size(sw, font.get_letter_height());

        if background_theme.is_some() {
            background.apply_theme(
                &theme,
                VIEW,
                "background",
                theme_flags::ALL ^ theme_flags::PATH,
            );
        }

        if resource_manager::file_exists(&image_path) {
            background.set_image(&image_path, false);
        }

        if theme.get_element(VIEW, "label", "text").is_some() {
            text.apply_theme(&theme, VIEW, "label", theme_flags::ALL ^ theme_flags::TEXT);
        }

        // Splash background
        if let Some(e) = theme.get_element(VIEW, "splash", "splash")
            && e.has("backgroundColor")
        {
            background_color = e.get_uint("backgroundColor");
        }

        // Progressbar
        let mut inactive_progressbar = BarPart::new(INACTIVE_COLOR, INACTIVE_COLOR_END);
        inactive_progressbar.apply(&theme, "progressbar");
        let inactive_progressbar = inactive_progressbar.finish();

        // the fill takes the track's theme, then its own colors, then the
        // "progressbar:active" element
        let mut active_progressbar = BarPart::new(ACTIVE_COLOR, ACTIVE_COLOR_END);
        active_progressbar.apply(&theme, "progressbar");
        active_progressbar.color = ACTIVE_COLOR;
        active_progressbar.color_end = ACTIVE_COLOR_END;
        active_progressbar.apply(&theme, "progressbar:active");
        let active_progressbar = active_progressbar.finish();

        let mut extras = ThemeData::make_extras(&theme, VIEW);
        extras.sort_by(|a, b| {
            a.borrow()
                .get_z_index()
                .partial_cmp(&b.borrow().get_z_index())
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        Self {
            background,
            text,
            percent: -1.0,
            inactive_progressbar,
            active_progressbar,
            background_color,
            extras,
        }
    }

    /// `update(text, percent = -1)`.
    pub fn update(&mut self, text: &str, percent: f32) {
        self.text.set_text(text);
        self.percent = percent;
    }

    /// The progress text.
    #[cfg(test)]
    pub fn text(&self) -> &str {
        self.text.text()
    }

    /// `render(opacity, swapBuffers = true)`.
    pub fn render(&mut self, opacity: f32, swap_buffers: bool) {
        if opacity == 0.0 {
            return;
        }

        let alpha = (opacity * 255.0) as u8;

        self.text.set_opacity(alpha);

        let trans = Transform::IDENTITY;
        renderer::set_matrix(&trans);
        renderer::draw_rect(
            0.0,
            0.0,
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
            (self.background_color & 0xFFFFFF00) | u32::from(alpha),
            (self.background_color & 0xFFFFFF00) | u32::from(alpha),
        );

        for extra in &self.extras {
            extra.borrow_mut().set_opacity(alpha);
        }
        self.render_extras(&trans, f32::MIN, 5.0);

        self.background.set_opacity(alpha);
        self.background.render(&trans);

        self.render_extras(&trans, 5.0, 10.0);

        if self.percent >= 0.0 {
            renderer::set_matrix(&trans);
            self.render_progressbar(&trans, alpha);
        }

        if !self.text.text().is_empty() {
            self.text.render(&trans);
        }

        self.render_extras(&trans, 10.0, f32::MAX);

        if swap_buffers {
            renderer::swap_buffers();
        }
    }

    fn render_extras(&self, trans: &Transform, from: f32, to: f32) {
        for extra in &self.extras {
            let z = extra.borrow().get_z_index();
            if z >= from && z < to {
                extra.borrow_mut().render(trans);
            }
        }
    }

    fn render_progressbar(&mut self, trans: &Transform, alpha: u8) {
        let percent = self.percent.min(1.0);
        self.inactive_progressbar.render(trans, alpha, 1.0);
        self.active_progressbar.render(trans, alpha, percent);
    }
}

/// The bar's track gradient.
const INACTIVE_COLOR: u32 = 0x6060607F;
const INACTIVE_COLOR_END: u32 = 0x9090907F;
/// The bar's fill gradient (Batocera's non-Windows layout).
const ACTIVE_COLOR: u32 = 0xDF1010FF;
const ACTIVE_COLOR_END: u32 = 0x4F0000FF;

/// `color` with its alpha multiplied by `alpha / 255`, as an image's
/// opacity does.
fn scale_alpha(color: u32, alpha: u8) -> u32 {
    let a = (color & 0xFF) * u32::from(alpha) / 255;
    (color & 0xFFFFFF00) | a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};

    /// A temporary home holding the theme set `batotheme`, selected, with
    /// `body` as its `splash.xml`.
    fn set_theme_dir(body: Option<&str>) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::set_home_path(dir.path().to_str().unwrap());
        let set = dir.path().join(".emulationstation/themes/batotheme");
        std::fs::create_dir_all(&set).unwrap();
        if let Some(body) = body {
            std::fs::write(set.join("splash.xml"), body).unwrap();
        }
        settings::set_string("ThemeSet", "batotheme");
        dir
    }

    #[test]
    fn retropie_theme_sets_keep_es_loading_screen() {
        let _home = fs::test_home_lock();
        settings::set_string("AlternateSplashScreen", "");
        let _dir = set_theme_dir(None);
        assert!(!loading_screen_is_themed());
        assert_eq!(custom_splash_screen_image(), DEFAULT_SPLASH_IMAGE);
        // Batocera shows its splash whatever the theme (the reloads of the
        // cabinet showed ES's loading screen), with our picture
        crate::core::installation::set_batocera_for_test(true);
        assert!(loading_screen_is_themed());
        assert_eq!(custom_splash_screen_image(), DEFAULT_SPLASH_IMAGE);
    }

    #[test]
    fn a_splash_file_or_an_alternate_picture_selects_the_splash() {
        let _home = fs::test_home_lock();
        settings::set_string("AlternateSplashScreen", "");
        let _dir = set_theme_dir(Some("<theme><formatVersion>7</formatVersion></theme>"));
        let home = fs::get_home_path();
        assert!(loading_screen_is_themed());
        assert!(
            theme_splash_file(true)
                .unwrap()
                .ends_with("/batotheme/splash.xml")
        );
        assert_eq!(theme_splash_file(false), None);

        settings::set_string("ThemeSet", "none");
        assert!(!loading_screen_is_themed());
        // a missing picture is ignored (`exists` results are cached: two paths)
        settings::set_string("AlternateSplashScreen", &format!("{home}/missing.png"));
        assert!(!loading_screen_is_themed());
        let picture = format!("{home}/boot.png");
        std::fs::write(&picture, b"x").unwrap();
        settings::set_string("AlternateSplashScreen", &picture);
        assert!(loading_screen_is_themed());
        assert_eq!(custom_splash_screen_image(), picture);
        settings::set_string("AlternateSplashScreen", "");
    }

    #[test]
    fn built_in_layout_draws_background_bar_and_text() {
        let _home = fs::test_home_lock();
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let _dir = set_theme_dir(None);
        settings::set_string("ThemeSet", "none");
        let mut splash = Splash::new(DEFAULT_SPLASH_IMAGE, true);
        splash.update("Loading system config...", 0.5);
        assert_eq!(splash.text(), "Loading system config...");
        splash.render(1.0, true);
        let frame = rec.0.borrow_mut().pop().unwrap();
        let rect = |i: usize| {
            let v = &frame[i].verts;
            (
                v[0].pos.x, v[0].pos.y, v[3].pos.x, v[3].pos.y, v[0].col, v[3].col,
            )
        };
        assert_eq!(rect(0), (0.0, 0.0, 1280.0, 720.0, 0x000000FF, 0x000000FF));
        // the picture covers the screen
        let picture = &frame[1].verts;
        assert!(picture[3].pos.x - picture[0].pos.x >= 1280.0);
        assert!(picture[3].pos.y - picture[0].pos.y >= 720.0);
        // y = 720 - 720 * 3 * 0.036 = 642.24, h = 25.92
        assert_eq!(
            rect(2),
            (
                320.0,
                642.0,
                960.0,
                668.0,
                INACTIVE_COLOR,
                INACTIVE_COLOR_END
            )
        );
        assert_eq!(
            rect(3),
            (320.0, 642.0, 640.0, 668.0, ACTIVE_COLOR, ACTIVE_COLOR_END)
        );
        // then the text glyphs, white, around 78% of the height
        assert!(frame.len() > 4);
        assert_eq!(frame[4].verts[0].col | 0xFF, 0xFFFFFFFF);

        // half opacity, no bar without a percent, no swap
        splash.update("", -1.0);
        splash.render(0.5, false);
        let frame = rec.frame();
        assert_eq!(frame[0].verts[0].col, 0x0000007F);
        assert_eq!(frame.len(), 2);
        // nothing at all at opacity 0
        splash.render(0.0, false);
        assert!(rec.frame().is_empty());
    }

    #[test]
    fn launch_splash_boxes_the_picture() {
        let _home = fs::test_home_lock();
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        let _dir = set_theme_dir(None);
        settings::set_string("ThemeSet", "none");
        let mut splash = Splash::new(DEFAULT_SPLASH_IMAGE, false);
        splash.update("Sonic the Hedgehog", -1.0);
        splash.render(1.0, false);
        let frame = rec.frame();
        let picture = &frame[1].verts;
        let (w, h) = (
            picture[3].pos.x - picture[0].pos.x,
            picture[3].pos.y - picture[0].pos.y,
        );
        assert!(
            w <= 1280.0 * 0.71 + 1.0 && h <= 720.0 * 0.55 + 1.0,
            "{w}x{h}"
        );
        // centered on (50%, 42%)
        let cx = (picture[3].pos.x + picture[0].pos.x) / 2.0;
        let cy = (picture[3].pos.y + picture[0].pos.y) / 2.0;
        assert!((cx - 640.0).abs() <= 1.0 && (cy - 720.0 * 0.42).abs() <= 1.0);
        assert!(frame.len() > 2);
    }

    #[test]
    fn alpha_scaling() {
        assert_eq!(scale_alpha(0x6060607F, 255), 0x6060607F);
        assert_eq!(scale_alpha(0xDF1010FF, 0x80), 0xDF101080);
        assert_eq!(scale_alpha(0xDF1010FF, 0), 0xDF101000);
    }
}
