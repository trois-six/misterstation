//! Batocera's `AsyncNotificationComponent`: the progress card (title, text,
//! optional action line, percent bar) background tasks show at the top
//! right of the screen (scraper, hasher, installer, updater...).
//! Re-implemented from Batocera's behavior; not part of RetroPie ES.
//!
//! The card is split in two:
//!
//! * [`AsyncNotificationComponent`], owned by the window on the UI thread,
//!   lays out and renders the card and runs its slide/fade animations;
//! * [`AsyncNotificationHandle`], `Send + Sync`, given to the task: its
//!   updates are stored in [`AsyncNotificationShared`] and wake the UI
//!   thread once (`UiThread::wake`).
//!
//! Lean differences with Batocera: the texts are applied in `update`
//! only when the task changed them (Batocera locks the card's mutex and
//! compares the three texts on every rendered frame); an update that
//! changes nothing does not wake the UI; dropping every clone of the
//! handle closes the card (Batocera leaks it on screen if its task forgets
//! `close()`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::component_grid::ComponentGrid;
use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, Font, font_size_small};
use crate::core::window::UiThread;

/// `ThemeData::getMenuTheme()->TextSmall.color` and `Text.color` (Batocera's
/// default menu theme, which RetroPie themes get).
const TEXT_COLOR: u32 = 0x777777FF;

/// The card's fade/slide time, in milliseconds.
const FADE_DURATION: i32 = 500;

/// The opacity of a shown card.
const CARD_OPACITY: i32 = 200;

/// `PADDING_PX`.
fn padding_px() -> f32 {
    renderer::get_screen_width() as f32 * 0.01
}

/// What the task wants shown, written by the handle, read by the card.
#[derive(Default)]
struct Next {
    title: String,
    game_name: String,
    action: String,
    percent: i32,
    close: bool,
}

/// The state shared by a card and its handle.
pub struct AsyncNotificationShared {
    /// `next` changed since the card last applied it.
    dirty: AtomicBool,
    next: Mutex<Next>,
}

impl Default for AsyncNotificationShared {
    fn default() -> Self {
        Self {
            dirty: AtomicBool::new(false),
            next: Mutex::new(Next {
                percent: -1,
                ..Next::default()
            }),
        }
    }
}

/// Closes the card when the last handle goes.
struct HandleInner {
    shared: Arc<AsyncNotificationShared>,
    ui: UiThread,
}

impl HandleInner {
    /// Applies `f` to the shared state and wakes the UI thread if it
    /// changed something.
    fn update(&self, f: impl FnOnce(&mut Next) -> bool) {
        let changed = f(&mut self
            .shared
            .next
            .lock()
            .unwrap_or_else(PoisonError::into_inner));
        if changed {
            self.shared.dirty.store(true, Ordering::Release);
            self.ui.wake();
        }
    }
}

impl Drop for HandleInner {
    fn drop(&mut self) {
        self.update(|n| !std::mem::replace(&mut n.close, true));
    }
}

/// The task's side of a card (`AsyncNotificationComponent*` in Batocera):
/// usable from any thread, cheap to clone.
#[derive(Clone)]
pub struct AsyncNotificationHandle(Arc<HandleInner>);

/// Replaces `dst` by `src`; true if it changed.
fn set_if_changed(dst: &mut String, src: &str) -> bool {
    if dst == src {
        return false;
    }
    src.clone_into(dst);
    true
}

impl AsyncNotificationHandle {
    pub(crate) fn new(shared: Arc<AsyncNotificationShared>, ui: UiThread) -> Self {
        Self(Arc::new(HandleInner { shared, ui }))
    }

    /// `updateTitle`.
    pub fn update_title(&self, text: &str) {
        self.0.update(|n| set_if_changed(&mut n.title, text));
    }

    /// `updateText(text, action = "")`.
    pub fn update_text(&self, text: &str, action: &str) {
        self.0.update(|n| {
            let a = set_if_changed(&mut n.game_name, text);
            set_if_changed(&mut n.action, action) || a
        });
    }

    /// `updatePercent`: a negative percent hides the bar.
    pub fn update_percent(&self, percent: i32) {
        self.0
            .update(|n| std::mem::replace(&mut n.percent, percent) != percent);
    }

    /// `close`: the card slides out, then goes.
    pub fn close(&self) {
        self.0.update(|n| !std::mem::replace(&mut n.close, true));
    }
}

/// `class AsyncNotificationComponent`.
pub struct AsyncNotificationComponent {
    base: GuiComponentBase,

    title: Rc<RefCell<TextComponent>>,
    game_name: Rc<RefCell<TextComponent>>,
    action: Option<Rc<RefCell<TextComponent>>>,

    grid: Rc<RefCell<ComponentGrid>>,
    frame: Rc<RefCell<NinePatchComponent>>,

    shared: Arc<AsyncNotificationShared>,

    percent: i32,

    running: bool,
    closing: bool,
    fade_out: f32,
    fade_time: i32,
    fade_out_opacity: i32,

    full_size: Vec2,
}

impl AsyncNotificationComponent {
    /// `AsyncNotificationComponent(window, actionLine = true)`.
    pub fn new(shared: Arc<AsyncNotificationShared>, action_line: bool) -> Self {
        let font = Font::get(font_size_small() as i32, Font::get_default_path());

        // Note : Don't localize this text -> It is only used to guess width calculation for the component.
        let width = font.size_text("TEXT FOR SIZE CALCULATION TEST", 1.5).x;

        let text = |color| {
            gui_component::make(TextComponent::with_text(
                "",
                font.clone(),
                color,
                Alignment::Left,
            ))
        };
        let title = text(TEXT_COLOR);
        let game_name = text(TEXT_COLOR);
        let action = action_line.then(|| text(TEXT_COLOR));

        // Batocera's TextComponent gives an empty text one line of height
        // (ES's gives it none): the card is sized for its lines
        let lines = if action.is_some() { 3.0 } else { 2.0 };
        let lines_height = lines * font.get_height(1.5);
        let padding = padding_px();
        let full_size = Vec2::new(width + 2.0 * padding, 2.0 * padding + lines_height);
        let grid_size = Vec2::new(width, lines_height);

        let frame = gui_component::make(NinePatchComponent::new(":/frame.png"));
        // Batocera: the menu theme's frame (ES's by default)
        super::menu_theme::menu_theme().apply_frame(&mut frame.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(
            1,
            if action.is_none() { 2 } else { 3 },
        )));

        let mut this = Self {
            base: GuiComponentBase::new(),
            title,
            game_name,
            action,
            grid,
            frame,
            shared,
            percent: -1,
            running: true,
            closing: false,
            fade_out: 0.0,
            fade_time: 0,
            fade_out_opacity: 0,
            full_size,
        };

        this.set_size_v(full_size);
        this.frame
            .borrow_mut()
            .fit_to(full_size, Vec3::ZERO, Vec2::new(-32.0, -32.0));
        this.base.add_child(this.frame.clone());

        {
            let mut grid = this.grid.borrow_mut();
            grid.set_position(
                (full_size.x - grid_size.x) / 2.0,
                (full_size.y - grid_size.y) / 2.0,
                0.0,
            );
            grid.set_size_v(grid_size);
            grid.set_entry(this.title.clone(), Vec2i::new(0, 0), false, true);
            grid.set_entry(this.game_name.clone(), Vec2i::new(0, 1), false, true);
            if let Some(action) = &this.action {
                grid.set_entry(action.clone(), Vec2i::new(0, 2), false, true);
            }
        }
        this.base.add_child(this.grid.clone());

        // FCA TopRight
        let pos_x = renderer::get_screen_width() as f32 * 0.99 - full_size.x;
        let pos_y = renderer::get_screen_height() as f32 * 0.02;
        this.set_position(pos_x, pos_y, 0.0);
        this.set_opacity(CARD_OPACITY as u8);
        this
    }

    /// `getFading`.
    pub fn get_fading(&self) -> f32 {
        self.fade_out
    }

    /// `isClosing`.
    pub fn is_closing(&self) -> bool {
        self.closing
    }

    /// `isRunning`.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// `getFullSize`.
    pub fn get_full_size(&self) -> Vec2 {
        self.full_size
    }

    /// The card slides in or out: frames are needed.
    pub fn is_animating(&self) -> bool {
        self.closing || self.fade_time <= FADE_DURATION
    }

    /// The bar's percent (`mPercent`).
    pub fn percent(&self) -> i32 {
        self.percent
    }

    /// The title, text and action lines.
    pub fn texts(&self) -> (String, String, Option<String>) {
        (
            self.title.borrow().text().to_owned(),
            self.game_name.borrow().text().to_owned(),
            self.action.as_ref().map(|a| a.borrow().text().to_owned()),
        )
    }

    /// `close`.
    fn close(&mut self) {
        self.closing = true;
        self.fade_time = -1;
    }

    /// What `render` takes from the task under the card's mutex in
    /// Batocera, here only when the handle changed something.
    fn apply_updates(&mut self) {
        if !self.shared.dirty.load(Ordering::Acquire)
            || !self.shared.dirty.swap(false, Ordering::AcqRel)
        {
            return;
        }
        let close;
        {
            let next = self
                .shared
                .next
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let set = |c: &Rc<RefCell<TextComponent>>, text: &str| {
                if c.borrow().text() != text {
                    c.borrow_mut().set_text(text);
                }
            };
            set(&self.game_name, &next.game_name);
            if let Some(action) = &self.action {
                set(action, &next.action);
            }
            set(&self.title, &next.title);
            self.percent = next.percent;
            close = next.close;
        }
        if close && !self.closing {
            self.close();
        }
    }
}

impl GuiComponent for AsyncNotificationComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    /// The frame follows the opacity (Batocera's `NinePatchComponent`
    /// does; ES's ignores it, so its colors carry the alpha).
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        let color = 0xFFFFFF00 | u32::from(opacity);
        {
            let mut frame = self.frame.borrow_mut();
            frame.set_edge_color(color);
            frame.set_center_color(color);
        }
        self.grid.borrow_mut().set_opacity(opacity);
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        self.frame.borrow_mut().render(&trans);

        let last_control = self.action.as_ref().unwrap_or(&self.game_name);
        let (last_pos, last_size) = {
            let c = last_control.borrow();
            (c.get_position(), c.get_size())
        };
        let grid_pos = self.grid.borrow().get_position();

        let x = grid_pos.x + last_pos.x;
        let mut y = grid_pos.y + last_pos.y;
        let w = last_size.x;
        let mut h = last_size.y;

        h /= 10.0;
        y += last_size.y;

        renderer::set_matrix(&trans);

        if self.percent >= 0 {
            let percent = (self.percent as f32 / 100.0).clamp(0.0, 1.0);
            let alpha =
                ((TEXT_COLOR & 0xFF) as f32 * (f32::from(self.get_opacity()) / 255.0)) as u8;
            let color = (TEXT_COLOR & 0xFFFFFF00) | u32::from(alpha);
            renderer::draw_rect(x, y, w * percent, h, color, color);
        }

        self.grid.borrow_mut().render(&trans);
    }

    fn update(&mut self, delta_time: i32) {
        self.apply_updates();
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        // compute fade effects

        if self.closing && self.fade_time == -1 {
            self.fade_out_opacity = i32::from(self.get_opacity());
            self.fade_time = 0;
            return;
        } else if self.fade_time < 500_000 {
            self.fade_time += delta_time;
        }

        let mut alpha = CARD_OPACITY;
        let duration = FADE_DURATION;

        if self.closing {
            if self.fade_time <= duration {
                alpha = (duration - self.fade_time) * 255 / duration;
                self.fade_out = (255 - alpha) as f32 / 255.0;
                alpha = (alpha * self.fade_out_opacity) / 255;
            } else {
                self.running = false;
                self.fade_out = 0.0;
            }
        } else if self.fade_time <= duration {
            let dt = (duration - self.fade_time) * 255 / duration;
            self.fade_out = (255 - dt) as f32 / 255.0;
            alpha = self.fade_time * alpha / duration;
        } else {
            self.fade_out = 0.0;
        }

        let alpha = alpha.clamp(0, 255) as u8;
        if alpha != self.get_opacity() {
            self.set_opacity(alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::window;

    fn card(action_line: bool) -> (AsyncNotificationComponent, AsyncNotificationHandle) {
        test_util::screen();
        let shared = Arc::new(AsyncNotificationShared::default());
        let handle = AsyncNotificationHandle::new(shared.clone(), window::ui_thread());
        (AsyncNotificationComponent::new(shared, action_line), handle)
    }

    #[test]
    fn layout_is_top_right_with_padding() {
        let _lock = test_util::settings_lock();
        let (c, _h) = card(true);
        let (c2, _h2) = card(false);
        let size = c.get_size();
        assert_eq!(size, c.get_full_size());
        let padding = 1280.0f32 * 0.01;
        let font = Font::get(font_size_small() as i32, Font::get_default_path());
        let width = font.size_text("TEXT FOR SIZE CALCULATION TEST", 1.5).x;
        assert_eq!(size.x, width + 2.0 * padding);
        // three lines vs two
        let line = font.get_height(1.5);
        assert!(
            (size.y - (2.0 * padding + 3.0 * line)).abs() < 0.01,
            "{size:?}"
        );
        assert!((c2.get_size().y - (2.0 * padding + 2.0 * line)).abs() < 0.01);
        assert_eq!(c.get_position().x, 1280.0 * 0.99 - size.x);
        assert_eq!(c.get_position().y, 720.0 * 0.02);
        assert_eq!(c.get_opacity(), 200);
    }

    #[test]
    fn updates_are_applied_once_and_only_when_changed() {
        let _lock = test_util::settings_lock();
        let (mut c, h) = card(true);
        assert!(!c.shared.dirty.load(Ordering::SeqCst));
        std::thread::scope(|s| {
            s.spawn(|| {
                h.update_title("SCRAPING");
                h.update_text("Sonic", "downloading");
                h.update_percent(42);
            });
        });
        assert!(c.shared.dirty.load(Ordering::SeqCst));
        c.update(16);
        assert_eq!(
            c.texts(),
            (
                "SCRAPING".to_owned(),
                "Sonic".to_owned(),
                Some("downloading".to_owned())
            )
        );
        assert_eq!(c.percent(), 42);
        // same values: nothing to wake for
        h.update_percent(42);
        h.update_title("SCRAPING");
        h.update_text("Sonic", "downloading");
        assert!(!c.shared.dirty.load(Ordering::SeqCst));
        h.update_percent(43);
        assert!(c.shared.dirty.load(Ordering::SeqCst));
        c.update(16);
        assert_eq!(c.percent(), 43);
        assert!(!c.shared.dirty.load(Ordering::SeqCst));
    }

    #[test]
    fn slides_in_then_out_after_close() {
        let _lock = test_util::settings_lock();
        let (mut c, h) = card(false);
        assert!(c.is_animating());
        c.update(250);
        // alpha = fadeTime * 200 / 500, fading = (255 - dt) / 255
        assert_eq!(c.get_opacity(), 100);
        let dt = (500 - 250) * 255 / 500;
        assert_eq!(c.get_fading(), (255 - dt) as f32 / 255.0);
        c.update(250);
        assert_eq!(c.get_opacity(), 200);
        c.update(1);
        assert_eq!(c.get_fading(), 0.0);
        assert_eq!(c.get_opacity(), 200);
        assert!(!c.is_animating());

        h.close();
        // the first update after close only records the opacity
        c.update(16);
        assert!(c.is_closing());
        assert!(c.is_animating());
        assert_eq!(c.get_opacity(), 200);
        c.update(250);
        assert_eq!(c.get_opacity(), ((500 - 250) * 255 / 500 * 200 / 255) as u8);
        assert!(c.is_running());
        c.update(251);
        assert!(!c.is_running());
        assert_eq!(c.get_fading(), 0.0);
    }

    #[test]
    fn dropping_every_handle_closes_the_card() {
        let _lock = test_util::settings_lock();
        let (mut c, h) = card(false);
        let h2 = h.clone();
        drop(h);
        c.update(16);
        assert!(!c.is_closing());
        drop(h2);
        c.update(16);
        assert!(c.is_closing());
    }

    #[test]
    fn the_bar_is_drawn_under_the_last_line() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        let (mut c, h) = card(true);
        c.update(1000);
        h.update_percent(50);
        c.update(16);
        c.render(&Transform::IDENTITY);
        let frame = rec.frame();
        let bar = frame
            .iter()
            .find(|cmd| cmd.texture.is_none() && cmd.verts[0].col == 0x777777C8)
            .expect("percent bar");
        let w = bar.verts[3].pos.x - bar.verts[0].pos.x;
        let font = Font::get(font_size_small() as i32, Font::get_default_path());
        let full = font.size_text("TEXT FOR SIZE CALCULATION TEST", 1.5).x;
        assert!((w - (full / 2.0).round()).abs() <= 1.0, "{w} vs {full}");

        // hidden for a negative percent
        h.update_percent(-1);
        c.update(16);
        c.render(&Transform::IDENTITY);
        let frame = rec.frame();
        assert!(
            !frame
                .iter()
                .any(|cmd| cmd.texture.is_none() && cmd.verts[0].col == 0x777777C8)
        );
    }
}
