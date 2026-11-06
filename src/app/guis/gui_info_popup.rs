//! Port of `es-app/src/guis/GuiInfoPopup.{h,cpp}`: the toast shown at the
//! top of the screen (collection edit mode, favorites, ...). It is not on
//! the GUI stack: it is installed with `window::set_info_popup` and the
//! window renders it after everything else until its duration is over.
//!
//! Batocera addition: the same popup as a stacked toast
//! ([`GuiInfoPopup::new_notification`], created by
//! `window::display_notification_message`). The window keeps a list of
//! them, top first, updates them every frame and lays them out
//! (`Window::layoutNotificationPopups`). A toast fades in and out in 250 ms
//! with a cubic ease, its scale following its opacity, and slides up when
//! the toast above it fades out. Its text uses the menu theme's text color
//! (0x777777FF by default, what RetroPie themes get), its frame the menu
//! theme's frame and `menuShader`. With a `batocera` theme, ES's popup
//! takes the menu theme's text and frame colors too. Icons are private-use glyphs of the icon font in the message
//! (U+F011 power, U+F028 music...).

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::menu_component::MenuFrameShader;
use crate::core::components::menu_theme::{apply_color_opacity, menu_theme};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::components::video_component::get_ticks;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_mini};
use crate::core::window::InfoPopup;

/// `class GuiInfoPopup : public GuiComponent, public Window::InfoPopup`.
pub struct GuiInfoPopup {
    base: GuiComponentBase,
    message: String,
    duration: i32,
    fadein: i32,
    fadeout: i32,
    alpha: i32,
    start_time: i32,
    grid: Rc<RefCell<ComponentGrid>>,
    frame: Rc<RefCell<NinePatchComponent>>,
    running: bool,
    /// A Batocera toast (see the module documentation).
    notification: bool,
    /// `mFadeOut`: how far the toast has faded out (0 to 1).
    fade_out: f32,
    /// The frame colors the alpha scales: the menu theme's
    /// (`Background.color`, `centerColor`), white with ES's frame.
    frame_colors: (u32, u32),
    /// Batocera's `mFrame->setPostProcessShader(Background.menuShader)`:
    /// computed for the popup at full scale, once per place (Batocera
    /// processes it again on every frame); inactive without a
    /// `menuShader` (every RetroPie theme).
    menu_shader: MenuFrameShader,
}

/// The toast's fade in / fade out time (`FADE_DURATION`).
const NOTIFICATION_FADE_DURATION: i32 = 250;

/// `Math::easeOutCubic`.
fn ease_out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

impl GuiInfoPopup {
    /// `GuiInfoPopup(window, message, duration, fadein = 500, fadeout = 500)`.
    pub fn new(message: &str, duration: i32, fadein: i32, fadeout: i32) -> Self {
        // Batocera: the menu theme's text color with a `batocera` theme
        let theme = menu_theme();
        let color = if theme.themed {
            theme.text_color
        } else {
            0x444444FF
        };
        Self::build(message, duration, fadein, fadeout, color, false)
    }

    /// Batocera's `GuiInfoPopup(window, message, duration)`: a stacked toast,
    /// driven by [`GuiComponent::update`].
    pub fn new_notification(message: &str, duration: i32) -> Self {
        Self::build(
            message,
            duration,
            NOTIFICATION_FADE_DURATION,
            NOTIFICATION_FADE_DURATION,
            // `ThemeData::getMenuTheme()->Text.color`
            menu_theme().text_color,
            true,
        )
    }

    fn build(
        message: &str,
        duration: i32,
        fadein: i32,
        fadeout: i32,
        color: u32,
        notification: bool,
    ) -> Self {
        // Batocera (T1): the screen reader says the toast, appended
        if crate::core::text_to_speech::is_enabled() {
            crate::core::text_to_speech::say(message, true);
        }
        let frame = gui_component::make(NinePatchComponent::new(""));
        let max_width = renderer::get_screen_width() as f32 * 0.9;
        let max_height = renderer::get_screen_height() as f32 * 0.2;

        let s = gui_component::make(TextComponent::with_text(
            "",
            Font::get(font_size_mini() as i32, Font::get_default_path()),
            color,
            Alignment::Center,
        ));

        // we do this to force the text container to resize and return an actual expected popup size
        s.borrow_mut().set_size(0.0, 0.0);
        s.borrow_mut().set_text(message);
        let mut size = s.borrow().get_size();

        // confirm the size isn't larger than the screen width, otherwise cap it
        if size.x > max_width {
            s.borrow_mut().set_size(max_width, size.y);
            size.x = max_width;
        }
        if size.y > max_height {
            s.borrow_mut().set_size(size.x, max_height);
            size.y = max_height;
        }

        // add a padding to the box
        let padding_x = (renderer::get_screen_width() as f32 * 0.03) as i32;
        let padding_y = (renderer::get_screen_height() as f32 * 0.02) as i32;
        size.x += padding_x as f32;
        size.y += padding_y as f32;

        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 3)));
        let mut this = Self {
            base: GuiComponentBase::new(),
            message: message.to_owned(),
            duration,
            fadein,
            fadeout,
            alpha: 0,
            start_time: 0,
            grid,
            frame,
            running: true,
            notification,
            fade_out: 0.0,
            frame_colors: (0xFFFFFFFF, 0xFFFFFFFF),
            menu_shader: MenuFrameShader::from_menu_theme(),
        };
        this.base.set_size_raw(size);

        let pos_x = renderer::get_screen_width() as f32 * 0.5 - size.x * 0.5;
        let pos_y = renderer::get_screen_height() as f32 * 0.02;

        this.set_position(pos_x, pos_y, 0.0);

        {
            let mut frame = this.frame.borrow_mut();
            // Batocera: the menu theme's frame (ES's by default)
            frame.set_image_path(":/frame.png");
            let theme = menu_theme();
            theme.apply_frame(&mut frame);
            frame.fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));
            this.frame_colors = (theme.background_color, theme.frame.center_color);
        }
        this.base.add_child(this.frame.clone());

        // we only init the actual time when we first start to render
        this.start_time = 0;

        {
            let mut grid = this.grid.borrow_mut();
            grid.set_size_v(size);
            grid.set_entry(s, Vec2i::new(0, 1), false, true);
        }
        this.base.add_child(this.grid.clone());
        this
    }

    /// `mMessage` (`getMessage`).
    pub fn message(&self) -> &str {
        &self.message
    }

    /// `isRunning`.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// `getFadeOut`.
    pub fn get_fade_out(&self) -> f32 {
        self.fade_out
    }

    /// The toast fades in or out (or has not started): it needs frames.
    pub fn is_animating(&self, cur_time: i32) -> bool {
        let elapsed = cur_time.wrapping_sub(self.start_time);
        self.start_time == 0 || elapsed <= self.fadein || elapsed >= self.duration - self.fadeout
    }

    /// Milliseconds until the toast starts fading out (0 once it does).
    pub fn ms_until_fade_out(&self, cur_time: i32) -> i32 {
        let elapsed = cur_time.wrapping_sub(self.start_time);
        (self.duration - self.fadeout - elapsed).max(0)
    }

    /// Batocera's `update`: the toast's fade in / out, as opacity and
    /// scale.
    fn update_notification(&mut self) {
        let cur_time = get_ticks() as i32;

        // we only init the actual time when we first start to render
        if self.start_time == 0 {
            self.start_time = cur_time;
        } else if cur_time.wrapping_sub(self.start_time) > self.duration
            || cur_time < self.start_time
        {
            // If we're past the popup duration, no need to render or if SDL reset : Stop
            self.running = false;
            self.fade_out = 1.0;
            return;
        }

        // compute fade in effect
        let elapsed = cur_time.wrapping_sub(self.start_time);
        let mut alpha = 255;

        if elapsed <= self.fadein {
            alpha = elapsed * 255 / self.fadein;
        } else if elapsed >= self.duration - self.fadeout {
            alpha = (-(elapsed - self.duration) * 255) / self.fadeout;
            self.fade_out = (255 - alpha) as f32 / 255.0;
        }

        let alpha = ((ease_out_cubic(alpha as f32 / 255.0) * 255.0) as i32).clamp(0, 255);
        self.alpha = alpha;

        // ES's NinePatchComponent ignores the opacity: its colors carry it
        self.grid.borrow_mut().set_opacity(alpha as u8);
        self.set_frame_alpha(alpha as u8);
        self.base.opacity = alpha as u8;
        self.set_scale(alpha as f32 / 255.0);
    }

    /// Batocera's `render`.
    fn render_notification(&mut self) {
        if !self.running {
            return;
        }

        // we use identity as we want to render on a specific window position, not on the view
        let trans = self.get_transform() * Transform::IDENTITY;

        self.render_menu_shader(&trans);
        renderer::set_matrix(&trans);
        self.base.render_children(&trans);
    }

    /// `render(parentTrans)`, shared by both base classes (one C++
    /// override serves `GuiComponent::render` and `InfoPopup::render`).
    fn render_popup(&mut self) {
        // we use identity as we want to render on a specific window position, not on the view
        let trans = self.get_transform() * Transform::IDENTITY;
        if self.running && self.update_state() {
            // if we're still supposed to be rendering it
            self.render_menu_shader(&trans);
            renderer::set_matrix(&trans);
            self.base.render_children(&trans);
        }
    }

    /// `updateState()`: the fade in / full / fade out alpha for the
    /// current time; false once the popup is over.
    fn update_state(&mut self) -> bool {
        let cur_time = get_ticks() as i32;

        // we only init the actual time when we first start to render
        // ES quirk: 0 is the "not started" marker, so a first render at
        // tick 0 starts the popup again on the next frame.
        if self.start_time == 0 {
            self.start_time = cur_time;
        }

        // compute fade in effect
        let elapsed = cur_time.wrapping_sub(self.start_time);
        if elapsed > self.duration {
            // we're past the popup duration, no need to render
            self.running = false;
            return false;
        } else if cur_time < self.start_time {
            // if SDL reset
            self.running = false;
            return false;
        } else if elapsed <= self.fadein {
            self.alpha = elapsed * 255 / self.fadein;
        } else if elapsed < self.duration - self.fadeout {
            self.alpha = 255;
        } else {
            self.alpha = -(elapsed - self.duration) * 255 / self.fadeout;
        }
        self.grid.borrow_mut().set_opacity(self.alpha as u8);

        // apply fade in effect to popup frame
        self.set_frame_alpha(self.alpha as u8);
        true
    }

    /// The frame's colors at `alpha` (ES: white, `0xFFFFFF00 | alpha`;
    /// Batocera: the menu theme's, scaled by the opacity).
    fn set_frame_alpha(&mut self, alpha: u8) {
        let mut frame = self.frame.borrow_mut();
        frame.set_edge_color(apply_color_opacity(self.frame_colors.0, alpha));
        frame.set_center_color(apply_color_opacity(self.frame_colors.1, alpha));
    }

    /// The `menuShader` layer under the frame: computed for the popup at
    /// full scale at its place (`trans` without the zoom), drawn with it.
    fn render_menu_shader(&mut self, trans: &Transform) {
        if !self.menu_shader.is_active() {
            return;
        }
        let mut rest = Transform::IDENTITY;
        rest.translate(self.get_position());
        let alpha = self.alpha.clamp(0, 255) as u8;
        self.menu_shader
            .render_scaled(&mut self.frame.borrow_mut(), &rest, trans, alpha);
    }
}

impl GuiComponent for GuiInfoPopup {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
    fn render(&mut self, _parent_trans: &Transform) {
        if self.notification {
            self.render_notification();
        } else {
            self.render_popup();
        }
    }
    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        if self.notification {
            self.update_notification();
        }
    }
}

impl InfoPopup for GuiInfoPopup {
    fn render(&mut self, _parent_trans: &Transform) {
        self.render_popup();
    }
    fn stop(&mut self) {
        self.running = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::components::video_component::set_test_ticks;

    fn popup(duration: i32, fadein: i32, fadeout: i32) -> GuiInfoPopup {
        test_util::screen();
        GuiInfoPopup::new("Hello popup", duration, fadein, fadeout)
    }

    /// The alpha after rendering at `ticks`, or `None` once it stopped.
    fn alpha_at(p: &mut GuiInfoPopup, ticks: u32) -> Option<i32> {
        set_test_ticks(Some(ticks));
        let running = p.update_state();
        set_test_ticks(None);
        running.then_some(p.alpha)
    }

    #[test]
    fn screen_reader_appends_toasts() {
        use crate::core::text_to_speech::test_support as tts;
        let _lock = test_util::settings_lock();
        test_util::screen();
        let _ = GuiInfoPopup::new_notification("SILENT", 1000);
        tts::start(None);
        let _ = GuiInfoPopup::new_notification("\u{F028} SONG TITLE", 1000);
        let _ = popup(4000, 500, 500);
        assert_eq!(
            tts::take_spoken(),
            [
                ("SONG TITLE".to_owned(), true),
                ("Hello popup".to_owned(), true)
            ]
        );
        tts::finish();
    }

    #[test]
    fn layout_is_centered_at_the_top_with_padding() {
        let _lock = test_util::settings_lock();
        let p = popup(4000, 500, 500);
        let size = p.get_size();
        let text_size = {
            let grid = p.grid.borrow();
            grid.get_size()
        };
        assert_eq!(size, text_size);
        assert!(size.x > (1280.0f32 * 0.03) as i32 as f32);
        assert!(size.x <= 1280.0 * 0.9 + (1280.0f32 * 0.03) as i32 as f32);
        let pos = p.get_position();
        assert_eq!(pos.x, 1280.0 * 0.5 - size.x * 0.5);
        assert_eq!(pos.y, 720.0 * 0.02);
        assert_eq!(p.message(), "Hello popup");
        assert_eq!(p.base.get_child_count(), 2);
    }

    #[test]
    fn long_messages_are_capped_to_the_screen_width() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let p = GuiInfoPopup::new(&"W".repeat(400), 4000, 500, 500);
        let padding_x = (1280.0f32 * 0.03) as i32 as f32;
        assert_eq!(p.get_size().x, 1280.0 * 0.9 + padding_x);
    }

    #[test]
    fn alpha_fades_in_holds_and_fades_out() {
        let _lock = test_util::settings_lock();
        let mut p = popup(4000, 500, 500);
        // the clock starts at the first render
        assert_eq!(alpha_at(&mut p, 10_000), Some(0));
        assert_eq!(alpha_at(&mut p, 10_250), Some(127));
        assert_eq!(alpha_at(&mut p, 10_500), Some(255));
        assert_eq!(alpha_at(&mut p, 12_000), Some(255));
        assert_eq!(alpha_at(&mut p, 13_499), Some(255));
        // fade out: -(elapsed - duration) * 255 / fadeout
        assert_eq!(alpha_at(&mut p, 13_500), Some(255));
        assert_eq!(alpha_at(&mut p, 13_750), Some(127));
        assert_eq!(alpha_at(&mut p, 14_000), Some(0));
        assert_eq!(p.grid.borrow().get_opacity(), 0);
        // past the duration: stops for good
        assert_eq!(alpha_at(&mut p, 14_001), None);
        assert!(!p.running);
    }

    #[test]
    fn alpha_is_applied_to_the_grid_and_the_frame() {
        let _lock = test_util::settings_lock();
        let mut p = popup(1500, 100, 200);
        assert_eq!(alpha_at(&mut p, 5_000), Some(0));
        assert_eq!(alpha_at(&mut p, 5_050), Some(127));
        assert_eq!(p.grid.borrow().get_opacity(), 127);
        assert_eq!(alpha_at(&mut p, 6_400), Some(127));
    }

    #[test]
    fn a_clock_reset_or_stop_ends_the_popup() {
        let _lock = test_util::settings_lock();
        let mut p = popup(4000, 500, 500);
        assert_eq!(alpha_at(&mut p, 10_000), Some(0));
        assert_eq!(alpha_at(&mut p, 9_000), None);

        let mut p = popup(4000, 500, 500);
        InfoPopup::stop(&mut p);
        set_test_ticks(Some(100));
        InfoPopup::render(&mut p, &Transform::IDENTITY);
        set_test_ticks(None);
        // render did nothing: the clock never started
        assert_eq!(p.start_time, 0);
    }

    /// A toast's (alpha, scale, fade out) after its update at `ticks`, or
    /// `None` once it stopped.
    fn toast_at(p: &mut GuiInfoPopup, ticks: u32) -> Option<(i32, f32, f32)> {
        set_test_ticks(Some(ticks));
        GuiComponent::update(p, 16);
        set_test_ticks(None);
        p.is_running()
            .then(|| (p.alpha, p.get_scale(), p.get_fade_out()))
    }

    #[test]
    fn toasts_fade_and_scale_with_a_cubic_ease() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let mut p = GuiInfoPopup::new_notification("\u{F011}  REBOOT", 2000);
        // same layout as ES's popup, Batocera's menu text color
        let es = GuiInfoPopup::new("\u{F011}  REBOOT", 2000, 500, 500);
        assert_eq!(p.get_size(), es.get_size());
        assert_eq!(p.get_position(), es.get_position());

        // the clock starts at the first update
        assert_eq!(toast_at(&mut p, 10_000), Some((0, 0.0, 0.0)));
        assert!(p.is_animating(10_000));
        // 125 ms: linear 127, eased 1 - (1 - 127/255)^3
        let eased = (ease_out_cubic(127.0 / 255.0) * 255.0) as i32;
        assert_eq!(
            toast_at(&mut p, 10_125),
            Some((eased, eased as f32 / 255.0, 0.0))
        );
        assert_eq!(p.grid.borrow().get_opacity(), eased as u8);
        assert_eq!(toast_at(&mut p, 10_250), Some((255, 1.0, 0.0)));
        assert!(!p.is_animating(10_300));
        assert_eq!(p.ms_until_fade_out(10_300), 2000 - 250 - 300);
        assert_eq!(toast_at(&mut p, 11_000), Some((255, 1.0, 0.0)));
        // fade out from duration - 250: fade out grows to 1
        let (alpha, _, fade) = toast_at(&mut p, 11_875).unwrap();
        let linear = 125 * 255 / 250;
        assert_eq!(
            alpha,
            (ease_out_cubic(linear as f32 / 255.0) * 255.0) as i32
        );
        assert_eq!(fade, (255 - linear) as f32 / 255.0);
        assert!(p.is_animating(11_875));
        assert_eq!(p.ms_until_fade_out(11_875), 0);
        // past the duration: stopped, fully faded out
        assert_eq!(toast_at(&mut p, 12_001), None);
        assert_eq!(p.get_fade_out(), 1.0);
    }

    #[test]
    fn a_stopped_toast_draws_nothing() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        let mut p = GuiInfoPopup::new_notification("hello", 2000);
        toast_at(&mut p, 10_000);
        toast_at(&mut p, 10_300);
        GuiComponent::render(&mut p, &Transform::IDENTITY);
        assert!(!rec.frame().is_empty());
        toast_at(&mut p, 20_000);
        GuiComponent::render(&mut p, &Transform::IDENTITY);
        assert!(rec.frame().is_empty());
    }

    /// A `batocera` menu theme: the toast's text and frame take the
    /// theme's colors (the frame's scaled by the alpha) and the
    /// `menuShader` shows under it, computed once at full scale and
    /// stretched while it zooms. ES's popup takes the theme's colors too.
    /// RetroPie themes: ES's colors, no layer.
    #[test]
    fn batocera_menu_theme_styles_the_toasts() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        test_util::screen();
        test_util::use_blur_menu_theme(true);
        let mut p = GuiInfoPopup::new_notification("\u{F011}  REBOOT", 2000);
        let text = |p: &GuiInfoPopup| {
            let grid = p.grid.borrow();
            let child = grid.base().get_child(0).clone();
            let child = child.borrow();
            child
                .as_any()
                .downcast_ref::<TextComponent>()
                .unwrap()
                .get_color()
        };
        assert_eq!(text(&p), 0x969696FF);
        let draw = |p: &mut GuiInfoPopup, ticks: u32| {
            set_test_ticks(Some(ticks));
            GuiComponent::update(p, 16);
            let frame = test_util::draw_over_flat(&rec, p);
            set_test_ticks(None);
            frame
        };
        draw(&mut p, 10_000);
        // zooming in: the layer computed for the toast at full scale
        let zooming = draw(&mut p, 10_050);
        let layers = test_util::menu_shader_layers(&zooming);
        assert_eq!(layers.len(), 1);
        let texture = layers[0].texture.clone().unwrap();
        assert!(p.get_scale() < 1.0);
        assert_eq!(
            p.frame.borrow().get_edge_color(),
            apply_color_opacity(0x242424D0, p.alpha as u8)
        );
        // shown: the same layer, wider
        let width = |c: &renderer::DrawCmd| c.verts[3].pos.x - c.verts[0].pos.x;
        let shown = draw(&mut p, 11_000);
        let shown_layers = test_util::menu_shader_layers(&shown);
        assert!(Rc::ptr_eq(
            &texture,
            shown_layers[0].texture.as_ref().unwrap()
        ));
        assert!(width(shown_layers[0]) > width(layers[0]));

        // ES's popup: the theme's text color
        assert_eq!(
            text(&GuiInfoPopup::new("EDITING", 2000, 500, 500)),
            0x969696FF
        );

        test_util::use_blur_menu_theme(false);
        assert_eq!(
            text(&GuiInfoPopup::new("EDITING", 2000, 500, 500)),
            0x444444FF
        );
        let mut p = GuiInfoPopup::new_notification("\u{F011}  REBOOT", 2000);
        assert_eq!(text(&p), 0x777777FF);
        draw(&mut p, 10_000);
        let frame = draw(&mut p, 11_000);
        assert!(test_util::menu_shader_layers(&frame).is_empty());
        assert_eq!(p.frame.borrow().get_edge_color(), 0xFFFFFFFF);
    }
}
