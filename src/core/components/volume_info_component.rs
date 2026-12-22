//! Batocera's `VolumeInfoComponent` (P5): a small menu-styled box at the
//! top left showing the system volume (a speaker icon, a vertical bar and
//! the percentage) for 2.65 s, then fading out in 250 ms, whenever the
//! volume changes; and Batocera's `BrightnessInfoComponent` (upstream
//! 7f5010e5), the same box laid out across the top center for the
//! backlight ([`LevelInfoComponent`], Batocera's `LevelInfoComponent`).
//!
//! Not an ES file; re-implemented from Batocera's behavior. Batocera reads
//! the mixer every 40 ms on the UI thread to notice a change; here the
//! volume control reports its own changes ([`notify_volume_changed`],
//! called by `volume_control::set_volume`), so nothing runs while the
//! volume stays the same. The box is built on the first change shown and
//! keeps the main loop rendering (`power_saver::hold`) only while visible.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

use super::menu_component::MenuFrameShader;
use super::menu_theme;
use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING, Font};
use crate::core::theme_data;

/// `VISIBLE_TIME`: how long the box stays fully shown.
pub const VISIBLE_TIME: i32 = 2650;
/// `FADE_TIME`: the fade-out after it.
pub const FADE_TIME: i32 = 250;

/// The last volume reported by [`notify_volume_changed`] and not shown yet,
/// `-1` when none. Written by the volume control (any thread), taken by
/// the window on the UI thread.
static PENDING: AtomicI32 = AtomicI32::new(-1);

/// Reports a change of the system volume to `volume` percent (0-100).
/// Cheap and callable from any thread: the window shows it at its next
/// frame (a change made from another thread wakes the main loop).
pub fn notify_volume_changed(volume: i32) {
    PENDING.store(volume.clamp(0, 100), Ordering::Release);
    power_saver::push_refresh_event();
}

/// The volume reported since the last call, if any.
pub fn take_pending_volume() -> Option<i32> {
    if PENDING.load(Ordering::Acquire) < 0 {
        return None;
    }
    let volume = PENDING.swap(-1, Ordering::AcqRel);
    (volume >= 0).then_some(volume)
}

/// `PADDING_PX`.
fn padding_px() -> f32 {
    renderer::get_screen_width() as f32 * 0.006
}

/// `PADDING_BAR`.
fn padding_bar(small_screen: bool) -> f32 {
    let w = renderer::get_screen_width() as f32;
    if small_screen { w * 0.02 } else { w * 0.006 }
}

/// The label of a volume: `X` when muted, else the percentage.
pub fn volume_label(volume: i32) -> String {
    if volume == 0 {
        "X".to_owned()
    } else {
        format!("{volume}%")
    }
}

/// What a [`LevelInfoComponent`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelKind {
    /// Batocera's `VolumeInfoComponent`: a vertical bar at the top left.
    Volume,
    /// Batocera's `BrightnessInfoComponent` (upstream 7f5010e5): a
    /// horizontal bar at the top center.
    Brightness,
}

/// Font Awesome's `volume-up`, `volume-off` and `sun-o` glyphs (Batocera's
/// icons, from the fonts' Font Awesome fallback).
const ICON_VOLUME: &str = "\u{F028}";
const ICON_MUTED: &str = "\u{F026}";
const ICON_BRIGHTNESS: &str = "\u{F185}";

/// The volume box: [`LevelInfoComponent`] showing the volume.
pub type VolumeInfoComponent = LevelInfoComponent;

/// Batocera's `LevelInfoComponent` (upstream 7f5010e5): a small
/// menu-styled box showing a level (an icon, a bar and the percentage) for
/// 2.65 s after it changes, then fading out in 250 ms; the volume box and
/// the brightness box.
pub struct LevelInfoComponent {
    base: GuiComponentBase,
    kind: LevelKind,
    frame: Rc<RefCell<NinePatchComponent>>,
    icon: Rc<RefCell<TextComponent>>,
    label: Rc<RefCell<TextComponent>>,
    /// Batocera's `mFrame->setPostProcessShader(Background.menuShader)`:
    /// computed for the box at full scale, once per place (Batocera
    /// processes it again on every frame); inactive without a
    /// `menuShader` (every RetroPie theme).
    menu_shader: MenuFrameShader,
    small_screen: bool,
    /// `mLevel`.
    volume: i32,
    /// `mDisplayTime`: milliseconds since shown, `-1` when hidden.
    display_time: i32,
    /// The power saver is held while the box shows.
    held: bool,
    /// The bar colors (`Text.color`, `TextSmall.color`).
    bar_color: u32,
    level_color: u32,
}

impl LevelInfoComponent {
    /// `VolumeInfoComponent(window)`: styled by the current menu theme.
    pub fn new() -> Self {
        Self::with_kind(LevelKind::Volume)
    }

    /// `BrightnessInfoComponent(window)` (upstream 7f5010e5).
    #[must_use]
    pub fn brightness() -> Self {
        Self::with_kind(LevelKind::Brightness)
    }

    /// `LevelInfoComponent(window)`, then the layout of `kind`.
    fn with_kind(kind: LevelKind) -> Self {
        let theme = menu_theme::menu_theme();
        let background = theme_data::menu::get_menu_theme().background.clone();
        let small_screen = theme_data::environment().small_screen;

        let font = if small_screen {
            theme.text_font()
        } else {
            theme.text_small_font()
        };
        // the glyph is drawn small for its font size
        let icon_font = Font::get(font.get_size() * 13 / 10, font.get_path());

        let pad = padding_px();
        let (screen_w, screen_h) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let text_size = font.size_text("100%", DEFAULT_LINE_SPACING);
        let mut icon =
            TextComponent::with_text("", icon_font.clone(), theme.text_color, Alignment::Center);
        let mut label = TextComponent::with_text("", font, theme.text_color, Alignment::Center);

        let (full_size, position) = match kind {
            LevelKind::Volume => {
                let mut full_size = Vec2::new(2.0 * pad + text_size.x, 0.0);
                full_size.y = full_size.x * 2.5;
                let icon_height = icon_font.size_text(ICON_VOLUME, DEFAULT_LINE_SPACING).y;
                full_size.y += icon_height;

                let h = text_size.y + pad;
                icon.set_position(0.0, full_size.y - h - icon_height, 0.0);
                icon.set_size(full_size.x, icon_height);
                label.set_position(0.0, full_size.y - h, 0.0);
                label.set_size(full_size.x, h);

                // FCA TopLeft
                (full_size, Vec2::new(screen_w * 0.02, screen_h * 0.04))
            }
            LevelKind::Brightness => {
                // as thick as the volume bar
                let thickness = text_size.x - 2.0 * padding_bar(small_screen);
                let label_w = text_size.x + 2.0 * pad;
                let full_size = Vec2::new(
                    screen_w * if small_screen { 0.42 } else { 0.24 },
                    thickness + 4.0 * pad,
                );

                icon.set_text(ICON_BRIGHTNESS);
                let icon_w = icon_font.size_text(ICON_BRIGHTNESS, DEFAULT_LINE_SPACING).x;
                icon.set_position(pad * 3.0, 0.0, 0.0);
                icon.set_size(icon_w, full_size.y);
                label.set_position(full_size.x - label_w - pad, 0.0, 0.0);
                label.set_size(label_w, full_size.y);

                let pos = Vec2::new((screen_w - full_size.x) / 2.0, screen_h * 0.04);
                (full_size, pos)
            }
        };

        let mut frame = NinePatchComponent::new(&background.path);
        frame.set_edge_color(background.color);
        frame.set_center_color(background.center_color);
        frame.set_corner_size_v(background.corner_size);
        frame.fit_to(full_size, Vec3::ZERO, Vec2::new(-32.0, -32.0));
        let frame = gui_component::make(frame);
        let icon = gui_component::make(icon);
        let label = gui_component::make(label);

        let mut c = Self {
            base: GuiComponentBase::new(),
            kind,
            frame: frame.clone(),
            icon: icon.clone(),
            label: label.clone(),
            menu_shader: MenuFrameShader::from_menu_theme(),
            small_screen,
            volume: -1,
            display_time: -1,
            held: false,
            bar_color: theme.text_color,
            level_color: theme.text_small_color,
        };
        c.set_size_v(full_size);
        c.base.add_child(frame);
        c.base.add_child(icon);
        c.base.add_child(label);
        c.set_position(position.x, position.y, 0.0);
        c.set_visible(false);
        c
    }

    /// Whether the box is on screen (shown or fading out).
    #[cfg(test)]
    pub fn is_showing(&self) -> bool {
        self.display_time >= 0
    }

    /// The text shown.
    #[cfg(test)]
    pub fn label_text(&self) -> String {
        self.label.borrow().text().to_owned()
    }

    /// Shows `level` (the part of Batocera's `update` that runs when the
    /// level read differs from `mLevel`: `onLevelChanged`, then shown).
    pub fn show(&mut self, level: i32) {
        self.volume = level;
        match self.kind {
            LevelKind::Volume => {
                self.icon
                    .borrow_mut()
                    .set_text(if level == 0 { ICON_MUTED } else { ICON_VOLUME });
                self.label.borrow_mut().set_text(&volume_label(level));
            }
            LevelKind::Brightness => {
                self.label.borrow_mut().set_text(&format!("{level}%"));
            }
        }
        self.display_time = 0;
        if !self.is_visible() {
            self.set_visible(true);
            if !self.held {
                power_saver::hold();
                self.held = true;
            }
        }
    }

    /// Hides the box at once (a new window init, a theme change).
    pub fn hide(&mut self) {
        self.display_time = -1;
        self.set_visible(false);
        // what is under the box when it shows again is another screen
        self.menu_shader.reset();
        if self.held {
            power_saver::release();
            self.held = false;
        }
    }

    /// `renderBar`: the bar's back and its level, in the box's frame.
    fn render_bar(&self, back: u32, level: u32) {
        let pad = padding_px();
        let size = self.get_size();
        let percent = self.volume as f32 / 100.0;
        match self.kind {
            LevelKind::Volume => {
                let bar = padding_bar(self.small_screen);
                let x = pad + bar;
                let y = pad * 2.0;
                let w = size.x - 2.0 * pad - 2.0 * bar;
                let h = self.icon.borrow().get_position().y - y;
                renderer::draw_rect(x, y, w, h, back, back);
                let px = h * percent;
                renderer::draw_rect(x, y + h - px, w, px, level, level);
            }
            LevelKind::Brightness => {
                let icon = self.icon.borrow();
                let x = icon.get_position().x + icon.get_size().x + pad * 2.0;
                let h = size.y - 4.0 * pad;
                let y = (size.y - h) / 2.0;
                let w = self.label.borrow().get_position().x - x;
                renderer::draw_rect(x, y, w, h, back, back);
                let px = w * percent;
                renderer::draw_rect(x, y, px, h, level, level);
            }
        }
    }
}

impl Default for LevelInfoComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LevelInfoComponent {
    fn drop(&mut self) {
        if self.held {
            power_saver::release();
        }
    }
}

impl GuiComponent for LevelInfoComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        if self.display_time >= 0 {
            self.display_time += delta_time;
            if self.display_time > VISIBLE_TIME + FADE_TIME {
                self.hide();
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() || self.display_time < 0 {
            return;
        }

        let opacity = (255 - ((self.display_time - VISIBLE_TIME) * 255 / FADE_TIME).max(0)).max(0);
        let scale = opacity as f32 / 255.0;
        self.set_opacity(opacity as u8);
        self.set_scale(scale);

        let mut trans = *parent_trans * self.get_transform();
        if self.kind == LevelKind::Brightness {
            // Batocera's `setScaleOrigin(0.5, 0)`: it zooms out to its top
            // center
            let pos = self.get_position();
            let shift = self.get_size().x * 0.5 * (1.0 - scale);
            trans = *parent_trans;
            trans.translate(Vec3::new(pos.x + shift, pos.y, 0.0));
            trans.scale(scale);
        }
        if self.menu_shader.is_active() {
            // the box at full scale, at its place
            let mut rest = *parent_trans;
            rest.translate(self.get_position());
            self.menu_shader.render_scaled(
                &mut self.frame.borrow_mut(),
                &rest,
                &trans,
                opacity as u8,
            );
        }
        self.base.render_children(&trans);

        renderer::set_matrix(&trans);

        let half = (opacity / 2) as u32;
        let back = (self.bar_color & 0xFFFFFF00) | half;
        let level = (self.level_color & 0xFFFFFF00) | opacity as u32;
        self.render_bar(back, level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;

    #[test]
    fn labels() {
        assert_eq!(volume_label(0), "X");
        assert_eq!(volume_label(42), "42%");
        assert_eq!(volume_label(100), "100%");
    }

    #[test]
    fn notifications_are_taken_once() {
        let _lock = test_util::settings_lock();
        assert_eq!(take_pending_volume(), None);
        notify_volume_changed(30);
        notify_volume_changed(140);
        assert_eq!(take_pending_volume(), Some(100));
        assert_eq!(take_pending_volume(), None);
    }

    #[test]
    fn shows_then_fades_and_releases_the_power_saver() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let mut v = VolumeInfoComponent::new();
        assert!(!v.is_showing());
        assert!(v.get_size().y > v.get_size().x);

        v.show(55);
        assert!(v.is_showing());
        assert_eq!(v.label_text(), "55%");
        assert!(v.held, "the power saver is held while shown");

        v.update(VISIBLE_TIME);
        assert!(v.is_showing());
        v.update(FADE_TIME);
        assert!(v.is_showing(), "still fading at the end of the fade");
        v.update(1);
        assert!(!v.is_showing());
        assert!(!v.held);
        assert!(!v.is_visible());

        // muted
        v.show(0);
        assert_eq!(v.label_text(), "X");
        drop(v);
    }

    #[test]
    fn draws_the_bar_proportional_to_the_volume() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        let mut v = VolumeInfoComponent::new();
        v.show(50);
        v.render(&Transform::IDENTITY);
        let frame = rec.frame();
        // the frame, the label, then the two rectangles of the bar
        let rects: Vec<_> = frame
            .iter()
            .filter(|c| c.texture.is_none() && c.verts.len() == 4)
            .collect();
        assert!(rects.len() >= 2, "{}", frame.len());
        let back = rects[rects.len() - 2];
        let level = rects[rects.len() - 1];
        let height = |c: &renderer::DrawCmd| c.verts[1].pos.y - c.verts[0].pos.y;
        let ratio = height(level) / height(back);
        assert!((ratio - 0.5).abs() < 0.05, "{ratio}");
        v.hide();
    }

    /// With a `batocera` menu theme the `menuShader` shows under the box:
    /// computed at full scale once, stretched while the box zooms out.
    /// None with a RetroPie theme.
    #[test]
    fn menu_shader_under_the_box_once() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        test_util::use_blur_menu_theme(true);
        let mut v = VolumeInfoComponent::new();
        v.show(50);
        let first = test_util::draw_over_flat(&rec, &mut v);
        let layers = test_util::menu_shader_layers(&first);
        assert_eq!(layers.len(), 1);
        let texture = layers[0].texture.clone().unwrap();
        let width = |c: &renderer::DrawCmd| c.verts[3].pos.x - c.verts[0].pos.x;
        let full_width = width(layers[0]);
        // fading out, zoomed to about half: the same layer, narrower
        v.update(VISIBLE_TIME + FADE_TIME / 2);
        let fading = test_util::draw_over_flat(&rec, &mut v);
        let layers = test_util::menu_shader_layers(&fading);
        assert_eq!(layers.len(), 1);
        assert!(std::rc::Rc::ptr_eq(
            &texture,
            layers[0].texture.as_ref().unwrap()
        ));
        assert!(width(layers[0]) < full_width * 0.6);
        v.hide();
        // shown again later: computed again (another screen under it)
        assert_eq!(v.menu_shader.layer().unwrap().mem_usage(), 0);

        test_util::use_blur_menu_theme(false);
        let mut v = VolumeInfoComponent::new();
        v.show(50);
        let frame = test_util::draw_over_flat(&rec, &mut v);
        assert!(test_util::menu_shader_layers(&frame).is_empty());
        v.hide();
    }
}
