//! The rest of `Window.cpp`: init/deinit, input, update, render, the
//! loading screen, help prompts, sleep and the screensaver. The GUI stack
//! bookkeeping (`pushGui`, `removeGui`, `peekGui`) is in `window.rs`.
//!
//! Split with the platform layer: ES's `Window::init` starts with
//! `Renderer::init()` and `Window::deinit` ends with `Renderer::deinit()`.
//! Here the platform layer owns the display, so it calls
//! `renderer::init(geometry, backend)` before [`init`] (which fails like ES
//! when no renderer is installed) and `renderer::deinit()` after
//! [`deinit`].
//!
//! Members ES creates in the constructor (`mHelp`, `mBackgroundOverlay`)
//! are created on first use. No `RefCell` borrow of the window state is held
//! while a GUI, the screensaver or the info popup runs.

use std::cell::RefCell;
use std::collections::{BTreeMap, btree_map};
use std::rc::Rc;

use super::{EsLoadingScreen, ScreenSaver, SplashState, gui_stack, peek_gui, with};
use crate::app::guis::gui_info_popup::GuiInfoPopup;
use crate::app::system_data::SystemDataRef;
use crate::core::backend::keycodes::{SDLK_g, SDLK_i, SDLK_m, SDLK_t};
use crate::core::backend::keymod;
use crate::core::components;
use crate::core::components::async_notification_component::AsyncNotificationComponent;
use crate::core::components::fps_overlay;
use crate::core::components::help_component::HelpComponent;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_theme;
use crate::core::components::video_component::get_ticks;
use crate::core::components::window_overlays;
use crate::core::gui_component::{ComponentRef, GuiComponent};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{self, DEVICE_KEYBOARD, Input, InputConfig, InputType};
use crate::core::input_manager;
use crate::core::math::{self, Transform, Vec2i, Vec3};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{
    FONT_PATH_REGULAR, Font, font_size_large, font_size_medium, font_size_small,
};
use crate::core::resources::resource_manager;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::scripting;
use crate::core::settings;
use crate::core::splash::{self, Splash};
use crate::core::utils::file_system_util as fs;

/// `mHelp` (created like ES's constructor does, on first use).
fn help() -> Rc<RefCell<HelpComponent>> {
    if let Some(help) = with(|w| w.help.clone()) {
        return help;
    }
    let help = Rc::new(RefCell::new(HelpComponent::new()));
    with(|w| w.help = Some(help.clone()));
    help
}

/// `mDefaultFonts`: the menu font at ES's small, medium and large sizes.
fn default_fonts() -> Vec<Rc<Font>> {
    vec![
        Font::get(font_size_small() as i32, FONT_PATH_REGULAR),
        Font::get(font_size_medium() as i32, FONT_PATH_REGULAR),
        Font::get(font_size_large() as i32, FONT_PATH_REGULAR),
    ]
}

/// `mBackgroundOverlay`.
fn background_overlay() -> Rc<RefCell<ImageComponent>> {
    if let Some(overlay) = with(|w| w.background_overlay.clone()) {
        return overlay;
    }
    let overlay = Rc::new(RefCell::new(ImageComponent::new()));
    with(|w| w.background_overlay = Some(overlay.clone()));
    overlay
}

fn screen_saver() -> Option<Rc<RefCell<dyn ScreenSaver>>> {
    with(|w| w.screen_saver.clone())
}

/// `Window::init`. The renderer must already be initialised by the platform
/// layer (see the module docs).
pub fn init() -> bool {
    // a new display: its first frames are drawn
    crate::core::frame_elision::reset();
    if !renderer::with_backend(|b| b.is_some()) {
        log::error!("Renderer failed to initialize!");
        return false;
    }

    resource_manager::reload_all();

    // ES instantiates ImageComponent / TextComponent directly in
    // ThemeData::makeExtras; register them before any theme is applied.
    components::register_theme_extras();

    //keep a reference to the default fonts, so they don't keep getting destroyed/recreated
    if with(|w| w.default_fonts.is_empty()) {
        let fonts = default_fonts();
        with(|w| w.default_fonts = fonts);
    }

    {
        let overlay = background_overlay();
        let mut overlay = overlay.borrow_mut();
        overlay.set_image(":/scroll_gradient.png", false);
        overlay.set_resize(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
    }

    // Batocera: the clock, the indicators, the volume box
    window_overlays::init();

    // update our help because font sizes probably changed
    if let Some(top) = peek_gui() {
        top.borrow_mut().update_help_prompts();
    }

    true
}

/// Calls `f` on each of Batocera's `screen` view extras, in order, taking
/// them from the window one at a time (`f` may reach the window): on every
/// loop, without copying the list (an allocation per update and per
/// frame).
fn for_each_screen_extra(mut f: impl FnMut(&ComponentRef)) {
    let mut i = 0;
    while let Some(extra) = with(|w| w.screen_extras.get(i).cloned()) {
        f(&extra);
        i += 1;
    }
}

/// `Window::deinit`, without the final `Renderer::deinit()` (the platform
/// layer's, see the module docs).
pub fn deinit() {
    // Batocera: the processed menu background and the screen extras
    reset_menu_background_shader();
    for extra in with(|w| w.screen_extras.clone()) {
        extra.borrow_mut().on_hide();
    }

    // Hide all GUI elements on uninitialisation - this disable
    for gui in gui_stack() {
        gui.borrow_mut().on_hide();
    }
    resource_manager::unload_all();
    // the software renderer's free large blocks go back to the system
    // while a game runs (not in ES)
    crate::core::renderer::software::blocks::clear();
}

/// `Window::input`.
pub(super) fn input(config: &InputConfig, input: Input) {
    // Some controllers report activity on axes which have no mapped action.
    // Keep forwarding these to input configuration dialogs, but do
    // not treat them as activity or wake a screensaver/sleeping window.
    if input.r#type == InputType::Axis && config.is_configured() {
        // Check both directions, including a mapped axis release.
        let axis = Input { value: 0, ..input };
        if config.get_mapped_to(axis).is_empty() {
            if !with(|w| w.sleeping || w.render_screen_saver)
                && let Some(top) = peek_gui()
                && top.borrow_mut().input(config, input)
            {
                with(|w| w.time_since_last_input = 0);
            }
            return;
        }
    }

    if let Some(ss) = screen_saver() {
        let active = ss.borrow_mut().is_screen_saver_active();
        if active
            && settings::get_bool("ScreenSaverControls")
            && ss.borrow_mut().input_during_screensaver(config, input)
        {
            with(|w| w.time_since_last_input = 0);
            return;
        }
    }

    if with(|w| w.sleeping) {
        with(|w| {
            w.sleeping = false;
            w.time_since_last_input = 0;
        });
        on_wake();
        return;
    }

    with(|w| w.time_since_last_input = 0);
    if input.value != 0 && cancel_screen_saver() {
        return;
    }

    let dbg_keyboard_key_press = settings::get_bool("Debug")
        && config.get_device_id() == DEVICE_KEYBOARD
        && input.value != 0;
    if dbg_keyboard_key_press
        && input.id == SDLK_g
        && input_manager::get_mod_state() & keymod::LCTRL != 0
    {
        // toggle debug grid with Ctrl-G
        settings::set_bool("DebugGrid", !settings::get_bool("DebugGrid"));
    } else if dbg_keyboard_key_press
        && input.id == SDLK_t
        && input_manager::get_mod_state() & keymod::LCTRL != 0
    {
        // toggle TextComponent debug view with Ctrl-T
        settings::set_bool("DebugText", !settings::get_bool("DebugText"));
    } else if dbg_keyboard_key_press
        && input.id == SDLK_i
        && input_manager::get_mod_state() & keymod::LCTRL != 0
    {
        // toggle TextComponent debug view with Ctrl-I
        settings::set_bool("DebugImage", !settings::get_bool("DebugImage"));
    } else if dbg_keyboard_key_press
        && input.id == SDLK_m
        && input_manager::get_mod_state() & keymod::LCTRL != 0
    {
        // Batocera: toggle the mouse debug view with Ctrl-M
        crate::core::mouse::set_debug_mouse(!crate::core::mouse::debug_mouse());
    } else {
        // Batocera: the controller activity bar sees every input
        window_overlays::input(config, input);

        if let Some(top) = peek_gui() {
            // this is where the majority of inputs will be consumed: the GuiComponent Stack
            top.borrow_mut().input(config, input);
        }
    }
}

/// `Window::update`.
pub(super) fn update(delta_time: i32) {
    // Batocera: the overlays (clock, indicators, volume box, frame limit)
    window_overlays::update(delta_time);
    // the descriptors the main loop's wait got that no overlay owns (the
    // MiSTer game drives' mount table); one thread-local test when none
    #[cfg(target_os = "linux")]
    crate::core::wait_fds::dispatch();

    // Batocera: the work other threads posted, then one toast
    if let Some(mut posted) = super::take_posted() {
        crate::core::frame_elision::request();
        super::process_posted_functions(&mut posted);
        accept_posted_notifications(posted);
    }
    process_notification_messages();

    let mut delta_time = delta_time;
    let frame_stats = with(|w| {
        if w.normalize_next_update {
            w.normalize_next_update = false;
            if delta_time > w.average_delta_time {
                delta_time = w.average_delta_time;
            }
        }

        w.frame_time_elapsed += delta_time;
        w.frame_count_elapsed += 1;
        // Batocera: every 250 ms (ES: 500)
        if w.frame_time_elapsed > fps_overlay::UPDATE_INTERVAL_MS {
            w.average_delta_time = w.frame_time_elapsed / w.frame_count_elapsed;
            Some((w.frame_time_elapsed, w.frame_count_elapsed))
        } else {
            None
        }
    });

    if let Some((frame_time_elapsed, frame_count_elapsed)) = frame_stats {
        if settings::get_bool("DrawFramerate") {
            // Batocera: the memory figures, in a framed box
            let stats = fps_overlay::MemoryStats::current();
            let text = fps_overlay::framerate_text(frame_time_elapsed, frame_count_elapsed, &stats);
            let cache = fps_overlay::build(&text);
            with(|w| w.frame_data_text = Some(cache));
        } else if fps_overlay::is_built() {
            with(|w| w.frame_data_text = None);
            fps_overlay::release();
        }

        with(|w| {
            w.frame_time_elapsed = 0;
            w.frame_count_elapsed = 0;
        });
    }

    with(|w| {
        w.time_since_last_input = w.time_since_last_input.wrapping_add_signed(delta_time);
    });

    if let Some(top) = peek_gui() {
        top.borrow_mut().update(delta_time);
    }

    // Batocera: the `screen` view's extras
    for_each_screen_extra(|extra| extra.borrow_mut().update(delta_time));

    // Update the screensaver
    if let Some(ss) = screen_saver() {
        ss.borrow_mut().update(delta_time);
    }

    update_async_notifications(delta_time);
    update_notification_popups(delta_time);
    update_notification_hold();
}

// Notifications (Batocera) ---------------------------------------------------

/// Takes the toasts and progress cards other threads created.
fn accept_posted_notifications(posted: super::Posted) {
    if !posted.messages.is_empty() {
        with(|w| w.notification_messages.extend(posted.messages));
    }
    for (shared, action_line) in posted.cards {
        // the part of `createAsyncNotificationComponent` that needs the UI
        // thread (fonts, textures)
        let card = Rc::new(RefCell::new(AsyncNotificationComponent::new(
            shared,
            action_line,
        )));
        with(|w| w.async_notifications.push(card));
    }
}

#[cfg(test)]
thread_local! {
    /// The toasts shown, for the tests.
    static TEST_TOASTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Tests: the toasts shown since the last call (after the window updates
/// that showed them).
#[cfg(test)]
pub fn take_test_toasts() -> Vec<String> {
    TEST_TOASTS.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

/// `Window::processNotificationMessages`: one new toast per update.
fn process_notification_messages() {
    let Some((message, duration)) = with(|w| w.notification_messages.pop_front()) else {
        return;
    };

    log::debug!("Notification message :{message}");
    #[cfg(test)]
    TEST_TOASTS.with(|t| t.borrow_mut().push(message.clone()));

    // Batocera's `processSongTitleNotifications`: a new song title replaces
    // the previous ones
    let song_icon = crate::core::audio_manager::SONG_TITLE_ICON;
    if message.starts_with(song_icon) {
        let removed: Vec<_> = with(|w| {
            let (titles, others) = std::mem::take(&mut w.notification_popups)
                .into_iter()
                .partition(|p| p.borrow().message().contains(song_icon));
            w.notification_popups = others;
            titles
        });
        drop(removed);
    }

    let info_popup = Rc::new(RefCell::new(GuiInfoPopup::new_notification(
        &message, duration,
    )));
    with(|w| w.notification_popups.push(info_popup));

    layout_notification_popups();
}

/// `Window::stopNotificationPopups`.
pub fn stop_notification_popups() {
    let popups = with(|w| std::mem::take(&mut w.notification_popups));
    if popups.is_empty() {
        return;
    }
    drop(popups);
    update_notification_hold();
}

/// `Window::updateNotificationPopups`.
fn update_notification_popups(delta_time: i32) {
    let count = with(|w| w.notification_popups.len());
    if count == 0 {
        return;
    }
    // (a toast on screen: its frames, static or not, are drawn)
    crate::core::frame_elision::request();
    let mut changed = false;

    for i in (0..count).rev() {
        let popup = with(|w| w.notification_popups[i].clone());
        popup.borrow_mut().update(delta_time);

        if !popup.borrow().is_running() {
            with(|w| w.notification_popups.remove(i));
            changed = true;
        } else if popup.borrow().get_fade_out() != 0.0 {
            changed = true;
        }
    }

    if changed {
        layout_notification_popups();
    }
}

/// `Window::layoutNotificationPopups`: stacks the toasts from the top,
/// sliding up the ones under a toast that fades out.
fn layout_notification_popups() {
    let mut pos_y = renderer::get_screen_height() as f32 * 0.02;
    let padding_y = pos_y as i32 as f32;

    let count = with(|w| w.notification_popups.len());
    for i in 0..count {
        let popup = with(|w| w.notification_popups[i].clone());
        let mut popup = popup.borrow_mut();
        let size_y = popup.get_size().y;
        let mut fading_out = popup.get_fade_out();
        if fading_out != 0.0 {
            // cubic ease in
            fading_out -= 1.0;
            fading_out = math::lerp(0.0, 1.0, fading_out * fading_out * fading_out + 1.0);

            pos_y -= (size_y + padding_y) * fading_out;
        }

        let x = popup.get_position().x;
        popup.set_position(x, pos_y, 0.0);
        pos_y += size_y + padding_y;
    }
}

/// `Window::updateAsyncNotifications`.
fn update_async_notifications(delta_time: i32) {
    let count = with(|w| w.async_notifications.len());
    if count > 0 {
        crate::core::frame_elision::request();
    }
    for i in (0..count).rev() {
        let card = with(|w| w.async_notifications[i].clone());
        card.borrow_mut().update(delta_time);

        if !card.borrow().is_running() {
            with(|w| w.async_notifications.remove(i));
        }
    }
}

/// Batocera pauses the power saver while a toast or a card is on screen.
/// Here it is held only while one animates; a static toast asks for a wake
/// when its fade-out starts, a card is redrawn when its task updates it.
fn update_notification_hold() {
    let (animating, next_change) = with(|w| {
        if w.notification_popups.is_empty() && w.async_notifications.is_empty() {
            return (false, None);
        }
        let now = get_ticks() as i32;
        let mut animating = false;
        let mut next: Option<i32> = None;
        for p in &w.notification_popups {
            let p = p.borrow();
            if p.is_animating(now) {
                animating = true;
            } else {
                let ms = p.ms_until_fade_out(now);
                next = Some(next.map_or(ms, |n| n.min(ms)));
            }
        }
        animating |= w
            .async_notifications
            .iter()
            .any(|c| c.borrow().is_animating());
        (animating, next)
    });

    let held = with(|w| std::mem::replace(&mut w.notification_hold, animating));
    if animating && !held {
        power_saver::hold();
    } else if !animating && held {
        power_saver::release();
    }
    if !animating && let Some(ms) = next_change {
        power_saver::wake_in(ms);
    }
}

/// `Window::renderAsyncNotifications`: the cards, top right, sliding in
/// from the right and up when closing.
fn render_async_notifications(trans: &Transform) {
    let count = with(|w| w.async_notifications.len());
    if count == 0 {
        return;
    }

    let padding_h = renderer::get_screen_width() as f32 * 0.01;

    let mut pos_y = renderer::get_screen_height() as f32 * 0.02;

    let mut first = true;
    for i in 0..count {
        let child = with(|w| w.async_notifications[i].clone());
        let mut child = child.borrow_mut();
        let size = child.get_size();
        let pos_x = renderer::get_screen_width() as f32 * 0.99 - size.x;

        let mut offset = size.y + padding_h;

        let mut fading_out = child.get_fading();
        let clipped = fading_out != 0.0 && child.is_closing();
        if fading_out != 0.0 {
            // cubic ease in
            fading_out -= 1.0;
            fading_out = math::lerp(0.0, 1.0, fading_out * fading_out * fading_out + 1.0);

            if child.is_closing() {
                child.set_position(pos_x, pos_y - (offset * fading_out), 0.0);
                offset -= offset * fading_out;

                let t = trans.translation();
                renderer::push_clip_rect(
                    Vec2i::new(
                        (t.x as i32 as f32 + pos_x - padding_h) as i32,
                        (t.y as i32 as f32 + if first { 0.0 } else { pos_y }) as i32,
                    ),
                    Vec2i::new(
                        (size.x + 2.0 * padding_h) as i32,
                        (size.y + if first { pos_y } else { 0.0 }) as i32,
                    ),
                );
            } else {
                child.set_position(pos_x + size.x * (1.0 - fading_out), pos_y, 0.0);
            }
        } else {
            child.set_position(pos_x, pos_y, 0.0);
        }

        child.render(trans);

        if clipped {
            renderer::pop_clip_rect();
        }

        pos_y += offset;
        first = false;
    }
}

/// The toasts, then the cards (`Window::render`'s "Render notifications").
fn render_notifications(transform: &Transform) {
    let count = with(|w| w.notification_popups.len());
    for i in 0..count {
        let popup = with(|w| w.notification_popups[i].clone());
        popup.borrow_mut().render(transform);
    }

    render_async_notifications(transform);
}

/// `Window::render`.
pub(super) fn render() {
    let transform = Transform::IDENTITY;

    // Batocera's `closeSplashScreen` after loading: the loading screen is
    // over once the main loop draws (the launch splash stays)
    drop(with(|w| match w.splash {
        Some(SplashState::Es(_) | SplashState::Splash { loading: true, .. }) => w.splash.take(),
        _ => None,
    }));

    // Batocera: inside a Sinden light gun's border, the whole UI (the
    // GUIs, the help bar, the popups) is laid out on the screen and shown
    // shrunk into the border (`Renderer::setScreenMargin`); the border and
    // the crosshairs are on the whole screen. Without a border, one test
    // and the margin left at (0, 0)
    let border = crate::core::gun_manager::border_margin(with(|w| w.render_screen_saver));
    let margin = border.unwrap_or((0, 0));
    renderer::set_screen_margin(margin.0, margin.1);

    let (bottom, top) = with(|w| {
        w.rendered_help_prompts = false;
        (
            w.gui_stack.first().map(|(_, g)| g.clone()),
            w.gui_stack.last().map(|(_, g)| g.clone()),
        )
    });

    // Deliberate difference (performance): under a screensaver that
    // covers the screen with opaque pixels (black, slideshow, video: not
    // dim), the GUIs, the help and the frame rate it hides are not drawn
    // (they are still updated: their timers and animations run as in ES).
    // ES draws them on every frame under it; their commands were recorded
    // and compared, and their frames drawn, for nothing (60 Hz for hours
    // when an animated view sits under the screensaver).
    let hidden = with(|w| w.render_screen_saver)
        && screen_saver().is_some_and(|ss| ss.borrow_mut().hides_screen());

    // MiSTer's menu core: the view alone may show its moving bottom image
    // in the FPGA's layer (never under a menu or a screensaver)
    renderer::allow_background_layer(
        !hidden
            && !with(|w| w.render_screen_saver)
            && matches!((&bottom, &top), (Some(b), Some(t)) if Rc::ptr_eq(b, t)),
    );

    // draw only bottom and top of GuiStack (if they are different)
    if hidden {
        // (only the screensaver shows)
    } else if let (Some(bottom), Some(top)) = (bottom, top) {
        let single = Rc::ptr_eq(&bottom, &top);
        // Batocera: the frozen screen processed by the menu theme's
        // `fadeShader` replaces the bottom GUI while a menu is open
        if single {
            reset_menu_background_shader();
        } else {
            render_menu_background_shader();
        }
        if !with(|w| w.menu_background.is_active()) {
            bottom.borrow_mut().render(&transform);
        }
        if !single {
            background_overlay().borrow_mut().render(&transform);
            top.borrow_mut().render(&transform);
        }
    } else {
        reset_menu_background_shader();
    }

    // Batocera: the Sinden border of a light gun (nothing without one)
    if border.is_some() {
        crate::core::gun_manager::render_borders(margin);
    }

    if !hidden && !with(|w| w.rendered_help_prompts) {
        help().borrow_mut().render(&transform);
    }

    if !hidden && settings::get_bool("DrawFramerate") {
        with(|w| {
            if let Some(cache) = &w.frame_data_text {
                fps_overlay::render(cache);
            }
        });
    }

    // Batocera: the clock, the controller activity bar, the network and
    // battery indicator (with every overlay off, this flag is the only
    // cost of the overlays in a frame)
    let overlays = window_overlays::is_active();
    if overlays {
        window_overlays::render(&transform, with(|w| w.gui_stack.len()));
    }

    let screensaver_time = settings::get_int("ScreenSaverTime") as u32;
    if with(|w| w.time_since_last_input) >= screensaver_time && screensaver_time != 0 {
        start_screen_saver(None);
    }

    // Render notifications (Batocera)
    if !with(|w| w.render_screen_saver) {
        render_notifications(&transform);
    }

    // Always call the screensaver render function regardless of whether the screensaver is active
    // or not because it may perform a fade on transition
    render_screen_saver();

    // Batocera: the `screen` view's extras, above everything else
    if !with(|w| w.render_screen_saver) {
        for_each_screen_extra(|extra| extra.borrow_mut().render(&transform));
    }

    // Batocera: the volume box
    if overlays {
        window_overlays::render_top(&transform);
    }

    // Batocera: the gun calibration screen and crosshairs (nothing without
    // a gun)
    crate::core::gun_manager::render_overlays(&transform, with(|w| w.render_screen_saver));

    // Batocera: the mouse pointer, where the platform draws none
    crate::core::mouse::render_cursor();

    let time_since_last_input = with(|w| w.time_since_last_input);
    if time_since_last_input >= screensaver_time && screensaver_time != 0 {
        let system_sleep_time = settings::get_int("SystemSleepTime") as u32;
        if !is_processing()
            && with(|w| w.allow_sleep)
            && system_sleep_time != 0
            && time_since_last_input >= system_sleep_time
        {
            with(|w| w.sleeping = true);
            on_sleep();
        }
    }

    // Mark the end of a frame for the texture cache so its eviction logic can
    // distinguish textures that were just rendered from older entries.
    TextureResource::next_bind_generation();

    // Batocera: FPS LIMIT, the wait before the buffers are swapped
    if overlays {
        window_overlays::end_frame();
    }
}

/// [`super::render_due`]: the screensaver would start, or the window go to
/// sleep, in this frame's [`render`] (the same tests).
pub(super) fn render_due() -> bool {
    let screensaver_time = settings::get_int("ScreenSaverTime") as u32;
    let (time_since_last_input, sleeping) = with(|w| (w.time_since_last_input, w.sleeping));
    // (a sleeping window is not rendered)
    if sleeping || screensaver_time == 0 || time_since_last_input < screensaver_time {
        return false;
    }
    if !with(|w| w.render_screen_saver) && screen_saver().is_some() {
        return true;
    }
    let system_sleep_time = settings::get_int("SystemSleepTime") as u32;
    system_sleep_time != 0
        && time_since_last_input >= system_sleep_time
        && with(|w| w.allow_sleep)
        && !is_processing()
}

/// Batocera's `Window::renderMenuBackgroundShader`: draws the frozen screen
/// processed by the menu theme's `fadeShader`, computing it once (see
/// [`MenuBackgroundShader`]). Without a `fadeShader` (every RetroPie theme)
/// it stays inactive and costs one menu-theme lookup per frame drawn with
/// a menu open.
///
/// Unlike Batocera, the cache is not reset by every `pushGui` /
/// `removeGui`: the frame read back is the one on display, which shows the
/// previous menu once a menu is open, so it is kept until the stack is
/// back to one GUI or the menu theme changes.
///
/// [`MenuBackgroundShader`]: renderer::effects::MenuBackgroundShader
fn render_menu_background_shader() {
    let theme = crate::core::theme_data::menu::get_menu_theme();
    let Some(shader) = theme.background.shader.as_ref() else {
        reset_menu_background_shader();
        return;
    };
    // a theme change since it was computed
    if with(|w| {
        w.menu_background_theme
            .as_ref()
            .is_some_and(|t| !Rc::ptr_eq(t, &theme))
    }) {
        reset_menu_background_shader();
    }
    let effect =
        renderer::effects::FrozenScreenEffect::from_shader(&shader.path, &shader.parameters);
    // taken out while it renders (the renderer is not the window)
    let mut menu_background = with(|w| std::mem::take(&mut w.menu_background));
    menu_background.render(effect);
    let active = menu_background.is_active();
    with(|w| {
        w.menu_background = menu_background;
        w.menu_background_theme = active.then_some(theme);
    });
}

/// Batocera's `Window::resetMenuBackgroundShader`: frees the processed
/// screen.
fn reset_menu_background_shader() {
    with(|w| {
        if w.menu_background.is_active() {
            w.menu_background.reset();
        }
        w.menu_background_theme = None;
    });
}

/// Batocera's `Window::onThemeChanged`: the `screen` view's extras of the
/// new theme (Batocera themes only, sorted by z-index), the menu
/// background overlay of its menu theme, and the processed menu background
/// dropped. The view controller calls it when the UI theme changes.
pub fn on_theme_changed(theme: Option<&Rc<crate::core::theme_data::ThemeData>>) {
    // the default fonts of the theme's fallback chain (Batocera's with a
    // Batocera theme, see `font::set_batocera_theme_fonts`), got again
    // when it changed
    if with(|w| {
        w.default_fonts
            .first()
            .is_some_and(|f| !f.has_current_fallback_fonts())
    }) {
        let fonts = default_fonts();
        with(|w| w.default_fonts = fonts);
    }

    let old = with(|w| std::mem::take(&mut w.screen_extras));
    for extra in old {
        extra.borrow_mut().on_hide();
    }
    let mut extras = match theme {
        Some(theme) if theme.is_batocera() => {
            crate::core::theme_data::ThemeData::make_extras(theme, "screen")
        }
        _ => Vec::new(),
    };
    extras.sort_by(|a, b| {
        a.borrow()
            .get_z_index()
            .partial_cmp(&b.borrow().get_z_index())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for extra in &extras {
        extra.borrow_mut().on_show();
    }
    with(|w| w.screen_extras = extras);

    {
        let fade_path = crate::core::theme_data::menu::get_menu_theme()
            .background
            .fade_path
            .clone();
        let overlay = background_overlay();
        let mut overlay = overlay.borrow_mut();
        overlay.set_image(&fade_path, false);
        overlay.set_resize(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
    }

    reset_menu_background_shader();

    // Batocera: the overlays styled by the new theme
    window_overlays::on_theme_changed(theme);
}

/// `Window::renderLoadingScreen(text, percent = -1, opacity = 255)`, which is
/// Batocera's `renderSplashScreen(text, percent)`: the themed splash when the
/// theme set has a `splash.xml` or `AlternateSplashScreen` is set, ES's
/// loading screen otherwise. The choice and the splash are kept until the
/// main loop's next frame (or [`close_splash_screen`]).
pub fn render_loading_screen(text: &str, percent: f32, opacity: u8) {
    if with(|w| w.splash.is_none()) {
        let state = if splash::loading_screen_is_themed() {
            SplashState::Splash {
                splash: Box::new(Splash::new(&splash::custom_splash_screen_image(), true)),
                loading: true,
            }
        } else {
            SplashState::Es(Box::default())
        };
        with(|w| w.splash = Some(state));
    }

    // rendered out of the window state (components may reach the window)
    match with(|w| w.splash.take()) {
        Some(SplashState::Splash {
            mut splash,
            loading,
        }) => {
            splash.update(text, percent);
            splash.render(f32::from(opacity) / 255.0, true);
            with(|w| w.splash = Some(SplashState::Splash { splash, loading }));
        }
        Some(SplashState::Es(mut screen)) => {
            render_es_loading_screen(text, percent, opacity, &mut screen);
            with(|w| w.splash = Some(SplashState::Es(screen)));
        }
        None => {}
    }
}

/// `Window::setCustomSplashScreen(imagePath, customText)`: the launch splash
/// of a game (its picture, else the default one, and its name), shown by
/// [`render_splash_screen`] until [`close_splash_screen`]. Nothing with
/// `HideWindow` (the frontend's window stays hidden while a game runs).
pub fn set_custom_splash_screen(image_path: &str, custom_text: &str) {
    if settings::get_bool("HideWindow") {
        return;
    }

    let image = if fs::exists(image_path) {
        image_path.to_owned()
    } else {
        splash::custom_splash_screen_image()
    };
    let mut splash = Box::new(Splash::new(&image, false));
    splash.update(custom_text, -1.0);
    with(|w| {
        w.splash = Some(SplashState::Splash {
            splash,
            loading: false,
        });
    });
}

/// `Window::renderSplashScreen(opacity, swapBuffers = true)`: draws the
/// current splash, if any (the launch splash fading in over the view).
pub fn render_splash_screen(opacity: f32, swap_buffers: bool) {
    if let Some(SplashState::Splash {
        mut splash,
        loading,
    }) = with(|w| w.splash.take())
    {
        splash.render(opacity, swap_buffers);
        with(|w| w.splash = Some(SplashState::Splash { splash, loading }));
    }
}

/// `Window::closeSplashScreen`.
pub fn close_splash_screen() {
    drop(with(|w| w.splash.take()));
}

/// ES's `Window::renderLoadingScreen`, with what it keeps for the loading
/// sequence ([`EsLoadingScreen`]): the logo is made once per screen size,
/// and the same screen (text, percent, opacity) is not drawn again (the
/// systems' loading asks every 10 ms, the screen changes once per system).
fn render_es_loading_screen(text: &str, percent: f32, opacity: u8, screen: &mut EsLoadingScreen) {
    let sw = renderer::get_screen_width();
    let sh = renderer::get_screen_height();
    let drawn = |d: &(String, u32, u8, i32, i32)| {
        d.0 == text && (d.1, d.2, d.3, d.4) == (percent.to_bits(), opacity, sw, sh)
    };
    if screen.drawn.as_ref().is_some_and(drawn) {
        return;
    }
    screen.drawn = Some((text.to_owned(), percent.to_bits(), opacity, sw, sh));

    let mut trans = Transform::IDENTITY;
    renderer::set_matrix(&trans);
    renderer::draw_rect(0.0, 0.0, sw as f32, sh as f32, 0x000000FF, 0x000000FF);

    if percent >= 0.0 {
        let base_height = 0.04f32;

        // ES quirk (kept): integer divisions of the screen size
        let w = (sw / 2) as f32;
        let h = sh as f32 * base_height;

        let x = (sw / 2) as f32 - w / 2.0;
        let y = sh as f32 - ((sh * 3) as f32 * base_height);

        let opacity = u32::from(opacity);
        renderer::draw_rect(x, y, w, h, 0x25252500 | opacity, 0x25252500 | opacity);
        renderer::draw_rect(
            x,
            y,
            w * percent,
            h,
            0x006C9E00 | opacity,
            0x006C9E00 | opacity,
        ); // 0xFFFFFFFF
    }

    // `:/splash.svg` is MiSTerStation's logo, in ES's 1280x720 viewBox, so
    // it is laid out as ES's
    if screen.logo.as_ref().is_none_or(|l| (l.1, l.2) != (sw, sh)) {
        let mut splash = ImageComponent::new_ex(true, true);
        splash.set_resize(sw as f32 * 0.6, 0.0);
        splash.set_image(":/splash.svg", false);
        let splash_size = splash.get_size();
        splash.set_position(
            (sw as f32 - splash_size.x) / 2.0,
            (sh as f32 - splash_size.y) / 2.0 * 0.6,
            0.0,
        );
        screen.logo = Some((splash, sw, sh));
    }
    if let Some((splash, _, _)) = &mut screen.logo {
        splash.render(&trans);
    }

    // ES bug fixed: ES throws (std::out_of_range, a crash) when init()
    // hasn't loaded the default fonts; the text is skipped instead.
    if let Some(font) = with(|w| w.default_fonts.get(1).cloned()) {
        let cache = font.build_text_cache_at(text, 0.0, 0.0, 0x656565FF);

        let x = math::round((sw as f32 - cache.metrics.size.x) / 2.0);
        let y = math::round(sh as f32 * 0.78);
        trans.translate(Vec3::new(x, y, 0.0));
        renderer::set_matrix(&trans);
        font.render_text_cache(Some(&cache));
    } else {
        log::error!("Window::renderLoadingScreen: default fonts not loaded");
    }

    renderer::swap_buffers();
}

/// `Window::renderHelpPromptsEarly`: used to render HelpPrompts before a
/// fade.
pub fn render_help_prompts_early() {
    help().borrow_mut().render(&Transform::IDENTITY);
    with(|w| w.rendered_help_prompts = true);
}

/// The order `setHelpPrompts` sorts prompts by.
const PROMPT_ORDER: [&str; 11] = [
    "up/down/left/right",
    "up/down",
    "left/right",
    "a",
    "b",
    "x",
    "y",
    "l",
    "r",
    "start",
    "select",
];

/// The order Batocera's `setHelpPrompts` sorts prompts by: its confirm
/// button (`BUTTON_OK`) where ES has `a`, its cancel button (`BUTTON_BACK`)
/// after the shoulders.
fn batocera_prompt_order() -> [&'static str; 11] {
    [
        "up/down/left/right",
        "up/down",
        "left/right",
        input_config::button_ok(),
        "x",
        "y",
        "l",
        "r",
        input_config::button_back(),
        "start",
        "select",
    ]
}

/// `Window::setHelpPrompts`.
pub(super) fn set_help_prompts(prompts: &[HelpPrompt], style: &HelpStyle) {
    // Batocera's order where its menu behaviors apply (a Batocera
    // installation, a `batocera` theme); it only moves `a` and `b`
    let batocera =
        prompts.iter().any(|p| p.0 == "a" || p.0 == "b") && menu_theme::batocera_menu_behaviors();
    let add_prompts = if batocera {
        merge_help_prompts(prompts, &batocera_prompt_order())
    } else {
        merge_help_prompts(prompts, &PROMPT_ORDER)
    };

    let help = help();
    help.borrow_mut().show(&add_prompts, style);

    // Batocera resets the clock here; the overlays also follow their
    // settings, which change in menus (this runs whenever one closes)
    window_overlays::refresh();
}

/// The dedup / dpad merge / sort part of `Window::setHelpPrompts`, sorted
/// by `order` ([`PROMPT_ORDER`], ES's, or Batocera's).
pub(crate) fn merge_help_prompts(prompts: &[HelpPrompt], order: &[&str; 11]) -> Vec<HelpPrompt> {
    let mut add_prompts: Vec<HelpPrompt> = Vec::new();

    let mut input_seen_map: BTreeMap<&str, bool> = BTreeMap::new();
    let mut mapped_to_seen_map: BTreeMap<&str, usize> = BTreeMap::new();
    for it in prompts {
        // only add it if the same icon hasn't already been added
        if let btree_map::Entry::Vacant(e) = input_seen_map.entry(it.0.as_str()) {
            e.insert(true);
            // this symbol hasn't been seen yet, what about the action name?
            if let Some(&mapped_to) = mapped_to_seen_map.get(it.1.as_str()) {
                // yes, it has!

                // can we combine? (dpad only)
                if (it.0 == "up/down" && add_prompts[mapped_to].0 != "left/right")
                    || (it.0 == "left/right" && add_prompts[mapped_to].0 != "up/down")
                {
                    // yes!
                    add_prompts[mapped_to].0 = "up/down/left/right".to_owned();
                    // don't need to add this to addPrompts since we just merged
                } else {
                    // no, we can't combine!
                    add_prompts.push(it.clone());
                }
            } else {
                // no, it hasn't!
                mapped_to_seen_map.insert(it.1.as_str(), add_prompts.len());
                add_prompts.push(it.clone());
            }
        }
    }

    // sort prompts so it goes [dpad_all] [dpad_u/d] [dpad_l/r] [a/b/x/y/l/r] [start/select]
    //
    // ES quirk: the comparator is `aVal > bVal`, so the order is actually
    // the reverse of the comment, and unknown buttons rank like
    // "up/down/left/right" (0). libstdc++'s std::sort is an insertion sort
    // (stable) for the few prompts a screen has; `sort_by` is stable too.
    // Batocera's comparator keeps the last match: its two names of the
    // same button never meet (BUTTON_OK and BUTTON_BACK are `a` and `b`)
    let val = |p: &HelpPrompt| order.iter().position(|m| *m == p.0).unwrap_or(0);
    add_prompts.sort_by_key(|a| std::cmp::Reverse(val(a)));

    add_prompts
}

/// `Window::onSleep`.
fn on_sleep() {
    crate::core::frame_elision::request();
    if settings::get_bool("Windowed") {
        log::info!("running windowed. No further onSleep() processing.");
        return;
    }

    let got_errors = scripting::fire_event("sleep", &[]);

    if got_errors == 0
        && with(|w| w.render_screen_saver)
        && let Some(ss) = screen_saver()
    {
        ss.borrow_mut().stop_screen_saver(false);
        with(|w| w.render_screen_saver = false);
    }
}

/// `Window::onWake`.
fn on_wake() {
    crate::core::frame_elision::request();
    scripting::fire_event("wake", &[]);
}

/// `Window::isProcessing`: true if at least one component on the stack is
/// processing.
fn is_processing() -> bool {
    gui_stack().iter().any(|c| c.borrow().is_processing())
}

/// `Window::startScreenSaver`.
pub fn start_screen_saver(system: Option<SystemDataRef>) {
    let Some(ss) = screen_saver() else {
        return;
    };
    if !with(|w| w.render_screen_saver) {
        // Batocera: the behavior as argument
        scripting::fire_event(
            "screensaver-start",
            &[&settings::get_string("ScreenSaverBehavior")],
        );
        // Batocera: the screen extras too
        for extra in with(|w| w.screen_extras.clone()) {
            extra.borrow_mut().on_screen_saver_activate();
        }
        // Tell the GUI components the screensaver is starting
        for gui in gui_stack() {
            gui.borrow_mut().on_screen_saver_activate();
        }

        ss.borrow_mut().start_screen_saver(system);
        with(|w| w.render_screen_saver = true);
        crate::core::frame_elision::request();
    }
}

/// [`super::wake_from_pointer`]: `Window::input`'s wake-up and
/// screensaver end, for the wheel.
pub(super) fn wake_from_pointer() -> bool {
    if with(|w| w.sleeping) {
        with(|w| {
            w.sleeping = false;
            w.time_since_last_input = 0;
        });
        on_wake();
        return true;
    }
    if with(|w| w.render_screen_saver) {
        with(|w| w.time_since_last_input = 0);
        cancel_screen_saver();
        return true;
    }
    false
}

/// Batocera's `Window::cancelScreenSaver` called by the screensaver once
/// the system is back from a suspend: the idle time reset too, so that the
/// screensaver does not start (and suspend) again at once, and a sleeping
/// window woken.
pub fn cancel_screen_saver_after_suspend() {
    with(|w| w.time_since_last_input = 0);
    cancel_screen_saver();
    if with(|w| w.sleeping) {
        with(|w| w.sleeping = false);
        on_wake();
    }
}

/// `Window::cancelScreenSaver`.
pub fn cancel_screen_saver() -> bool {
    let Some(ss) = screen_saver() else {
        return false;
    };
    if with(|w| w.render_screen_saver) {
        ss.borrow_mut().stop_screen_saver(false);
        with(|w| w.render_screen_saver = false);
        crate::core::frame_elision::request();
        scripting::fire_event("screensaver-stop", &[]);

        // Tell the GUI components the screensaver has stopped
        for gui in gui_stack() {
            gui.borrow_mut().on_screen_saver_deactivate();
        }
        for extra in with(|w| w.screen_extras.clone()) {
            extra.borrow_mut().on_screen_saver_deactivate();
        }

        return true;
    }

    false
}

/// `Window::renderScreenSaver`.
pub fn render_screen_saver() {
    if let Some(ss) = screen_saver() {
        ss.borrow_mut().render_screen_saver();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::file_data::FileDataRef;
    use crate::core::backend::keycodes::{SDLK_a, SDLK_g};
    use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::gui_component::{self as gc, GuiComponentBase};
    use crate::core::window;

    type Log = Rc<RefCell<Vec<String>>>;

    struct TestGui {
        base: GuiComponentBase,
        name: &'static str,
        log: Log,
        prompts: Vec<HelpPrompt>,
        processing: bool,
    }

    impl GuiComponent for TestGui {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
        fn input(&mut self, _config: &InputConfig, input: Input) -> bool {
            self.log
                .borrow_mut()
                .push(format!("{} input {}={}", self.name, input.id, input.value));
            true
        }
        fn update(&mut self, delta_time: i32) {
            self.log
                .borrow_mut()
                .push(format!("{} update {delta_time}", self.name));
        }
        fn render(&mut self, _parent_trans: &Transform) {
            self.log.borrow_mut().push(format!("{} render", self.name));
        }
        fn on_screen_saver_activate(&mut self) {
            self.log.borrow_mut().push(format!("{} ss-on", self.name));
        }
        fn on_screen_saver_deactivate(&mut self) {
            self.log.borrow_mut().push(format!("{} ss-off", self.name));
        }
        fn on_hide(&mut self) {
            self.log.borrow_mut().push(format!("{} hide", self.name));
        }
        fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
            self.prompts.clone()
        }
        fn is_processing(&self) -> bool {
            self.processing
        }
    }

    fn push(name: &'static str, log: &Log, prompts: &[(&str, &str)]) -> Rc<RefCell<TestGui>> {
        let gui = gc::make(TestGui {
            base: GuiComponentBase::new(),
            name,
            log: log.clone(),
            prompts: prompts
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                .collect(),
            processing: false,
        });
        window::push_gui(gc::as_ref(&gui));
        window::flush_deferred();
        gui
    }

    struct FakeSaver {
        log: Log,
        active: bool,
        consume: bool,
        hides: bool,
    }

    impl ScreenSaver for FakeSaver {
        fn start_screen_saver(&mut self, _system: Option<SystemDataRef>) {
            self.log.borrow_mut().push("saver start".into());
        }
        fn stop_screen_saver(&mut self, _to_resume: bool) {
            self.log.borrow_mut().push("saver stop".into());
        }
        fn render_screen_saver(&mut self) {}
        fn allow_sleep(&mut self) -> bool {
            true
        }
        fn update(&mut self, delta_time: i32) {
            self.log
                .borrow_mut()
                .push(format!("saver update {delta_time}"));
        }
        fn is_screen_saver_active(&mut self) -> bool {
            self.active
        }
        fn get_current_game(&mut self) -> Option<FileDataRef> {
            None
        }
        fn select_game(&mut self, _launch: bool) {}
        fn input_during_screensaver(&mut self, _config: &InputConfig, _input: Input) -> bool {
            self.consume
        }
        fn hides_screen(&mut self) -> bool {
            self.hides
        }
    }

    struct CtrlSource;

    impl EventSource for CtrlSource {
        fn poll_event(&mut self) -> Option<Event> {
            None
        }
        fn wait_event_timeout(&mut self, _timeout_ms: i32) -> Option<Event> {
            None
        }
        fn num_joysticks(&mut self) -> i32 {
            0
        }
        fn open_joystick(&mut self, _device_index: i32) -> Option<JoystickInfo> {
            None
        }
        fn close_joystick(&mut self, _id: JoystickId) {}
        fn joystick_axis(&mut self, _id: JoystickId, _axis: i32) -> i16 {
            0
        }
        fn mod_state(&mut self) -> u16 {
            keymod::LCTRL
        }
        fn set_text_input(&mut self, _enabled: bool) {}
    }

    fn keyboard() -> InputConfig {
        InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1")
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    fn take(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.borrow_mut())
    }

    fn p(a: &str, b: &str) -> HelpPrompt {
        (a.to_owned(), b.to_owned())
    }

    #[test]
    fn help_prompts_dedup_merge_and_sort() {
        let merged = merge_help_prompts(
            &[
                p("up/down", "choose"),
                p("left/right", "choose"),
                p("a", "launch"),
                p("a", "duplicate"),
                p("b", "back"),
                p("x", "back"),
                p("select", "options"),
                p("start", "menu"),
                p("hotkey", "foo"),
            ],
            &PROMPT_ORDER,
        );
        // ES quirk: descending order of the table; up/down + left/right with
        // the same action are not merged (the existing entry is up/down)
        assert_eq!(
            merged,
            [
                p("select", "options"),
                p("start", "menu"),
                p("x", "back"),
                p("b", "back"),
                p("a", "launch"),
                p("left/right", "choose"),
                p("up/down", "choose"),
                p("hotkey", "foo"),
            ]
        );
        // ES quirk: a dpad prompt sharing its action with a button replaces
        // that button's icon with the full dpad
        assert_eq!(
            merge_help_prompts(&[p("a", "select"), p("up/down", "select")], &PROMPT_ORDER),
            [p("up/down/left/right", "select")]
        );
        assert_eq!(
            merge_help_prompts(&[p("left/right", "x"), p("left/right", "y")], &PROMPT_ORDER),
            [p("left/right", "x")]
        );
    }

    /// Batocera's `setHelpPrompts` ranks its confirm button where ES has
    /// `a` and its cancel button after the shoulders: a game list's bar
    /// reads OPTIONS, MENU, BACK, SEARCH, SAVE STATES, GAME OPTIONS,
    /// CHOOSE on a Batocera installation (confirm `b`, cancel `a`), as
    /// Batocera 43.1 shows it; elsewhere ES's order stays.
    #[test]
    fn help_prompts_take_batocera_order_with_its_behaviors() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        renderer::set_screen_size(1280, 720);
        // Batocera's `ISimpleGameListView::getHelpPrompts` (16:9)
        let game_list = |ok: &str, back: &str| {
            vec![
                p("up/down", "choose"),
                p(back, "back"),
                p(ok, "game options (hold)"),
                p("select", "options"),
                p("x", "save states/favorite"),
                p("y", "search/random"),
                p("start", "menu"),
            ]
        };
        let bar = || help().borrow().prompts().to_vec();

        crate::core::installation::set_batocera_for_test(true);
        set_help_prompts(&game_list("b", "a"), &HelpStyle::default());
        assert_eq!(
            bar(),
            [
                p("select", "options"),
                p("start", "menu"),
                p("a", "back"),
                p("y", "search/random"),
                p("x", "save states/favorite"),
                p("b", "game options (hold)"),
                p("up/down", "choose"),
            ]
        );
        // the same prompts by ES's order: the cancel button before confirm
        assert_eq!(
            merge_help_prompts(&game_list("b", "a"), &PROMPT_ORDER)[2..],
            [
                p("y", "search/random"),
                p("x", "save states/favorite"),
                p("b", "game options (hold)"),
                p("a", "back"),
                p("up/down", "choose"),
            ]
        );

        // RetroPie files, a RetroPie theme: ES's order (confirm `a`)
        crate::core::installation::set_batocera_for_test(false);
        set_help_prompts(&game_list("a", "b"), &HelpStyle::default());
        assert_eq!(
            bar()[2..],
            [
                p("y", "search/random"),
                p("x", "save states/favorite"),
                p("b", "back"),
                p("a", "game options (hold)"),
                p("up/down", "choose"),
            ]
        );
    }

    #[test]
    fn pushed_gui_prompts_reach_the_help_bar() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        renderer::set_screen_size(1280, 720);
        let log = Log::default();
        let gui = push("a", &log, &[("b", "back"), ("a", "ok")]);
        assert_eq!(help().borrow().prompts(), [p("b", "back"), p("a", "ok")]);
        assert!(help().borrow().grid().is_some());
        window::remove_gui(gui.borrow().id());
        window::flush_deferred();
    }

    #[test]
    fn an_axis_without_an_action_wakes_nothing() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        let log = Log::default();
        let _top = push("top", &log, &[]);
        let axis = |id, value| Input::new(0, InputType::Axis, id, value, false);
        let pad = InputConfig::new(0, "pad", "guid");
        let mut up = axis(1, -1);
        up.configured = true;
        pad.map_input("up", up);

        // awake: the dialogs still see it, the idle time goes on unless used
        with(|w| w.time_since_last_input = 500);
        window::input(&pad, axis(4, 1));
        assert_eq!(take(&log), ["top input 4=1"]);

        with(|w| {
            w.sleeping = true;
            w.time_since_last_input = 500;
        });
        window::input(&pad, axis(4, 1));
        assert!(window::is_sleeping());
        assert_eq!(with(|w| w.time_since_last_input), 500);
        assert!(take(&log).is_empty());
        // both directions of a mapped axis, and its release, wake
        window::input(&pad, axis(1, 0));
        assert!(!window::is_sleeping());
    }

    #[test]
    fn input_goes_to_the_top_gui_unless_sleeping_or_screensaver() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        let log = Log::default();
        let _bottom = push("bottom", &log, &[]);
        let _top = push("top", &log, &[]);
        let cfg = keyboard();

        window::input(&cfg, key(SDLK_a, 1));
        assert_eq!(take(&log), ["top input 97=1"]);

        // waking up eats the input
        with(|w| {
            w.sleeping = true;
            w.time_since_last_input = 500;
        });
        window::input(&cfg, key(SDLK_a, 1));
        assert!(take(&log).is_empty());
        assert!(!window::is_sleeping());
        assert_eq!(with(|w| w.time_since_last_input), 0);

        // an active screensaver with controls consumes it
        let saver = Rc::new(RefCell::new(FakeSaver {
            log: log.clone(),
            active: true,
            consume: true,
            hides: false,
        }));
        window::set_screen_saver(saver.clone());
        window::input(&cfg, key(SDLK_a, 1));
        assert!(take(&log).is_empty());

        // a running screensaver is cancelled by a press, not a release
        saver.borrow_mut().consume = false;
        start_screen_saver(None);
        assert_eq!(take(&log), ["bottom ss-on", "top ss-on", "saver start"]);
        window::input(&cfg, key(SDLK_a, 0));
        assert_eq!(take(&log), ["top input 97=0"]);
        window::input(&cfg, key(SDLK_a, 1));
        assert_eq!(take(&log), ["saver stop", "bottom ss-off", "top ss-off"]);
        assert!(!cancel_screen_saver());
    }

    #[test]
    fn debug_keyboard_toggles_with_left_ctrl() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        input_manager::init(Box::new(CtrlSource));
        let log = Log::default();
        let _gui = push("gui", &log, &[]);
        let cfg = keyboard();

        // Debug off: Ctrl-G goes to the GUI
        window::input(&cfg, key(SDLK_g, 1));
        assert_eq!(take(&log), ["gui input 103=1"]);

        settings::set_bool("Debug", true);
        let grid = settings::get_bool("DebugGrid");
        window::input(&cfg, key(SDLK_g, 1));
        assert!(take(&log).is_empty());
        assert_eq!(settings::get_bool("DebugGrid"), !grid);
        // releases are not toggles
        window::input(&cfg, key(SDLK_g, 0));
        assert_eq!(take(&log), ["gui input 103=0"]);
        window::input(&cfg, key(SDLK_g, 1));
        assert_eq!(settings::get_bool("DebugGrid"), grid);
        let text = settings::get_bool("DebugText");
        window::input(&cfg, key(SDLK_t, 1));
        assert_eq!(settings::get_bool("DebugText"), !text);
        window::input(&cfg, key(SDLK_t, 1));
        let image = settings::get_bool("DebugImage");
        window::input(&cfg, key(SDLK_i, 1));
        assert_eq!(settings::get_bool("DebugImage"), !image);
        window::input(&cfg, key(SDLK_i, 1));
        settings::set_bool("Debug", false);

        drop(input_manager::deinit());
    }

    #[test]
    fn update_normalizes_delta_and_feeds_gui_and_screensaver() {
        test_util::screen();
        let _lock = test_util::settings_lock();
        let log = Log::default();
        let _gui = push("gui", &log, &[]);
        window::set_screen_saver(Rc::new(RefCell::new(FakeSaver {
            log: log.clone(),
            active: false,
            consume: false,
            hides: false,
        })));

        // average starts at 10
        window::normalize_next_update();
        window::update(100);
        assert_eq!(take(&log), ["gui update 10", "saver update 10"]);
        window::update(100);
        assert_eq!(with(|w| w.time_since_last_input), 110);
        // > 250ms (Batocera; ES: 500): average over the frames, counters
        // reset
        for _ in 0..2 {
            window::update(100);
        }
        assert_eq!(with(|w| w.average_delta_time), (10 + 3 * 100) / 4);
        assert_eq!(
            with(|w| (w.frame_time_elapsed, w.frame_count_elapsed)),
            (0, 0)
        );
        assert!(with(|w| w.frame_data_text.is_none()));
        window::normalize_next_update();
        take(&log);
        window::update(1000);
        assert_eq!(take(&log), ["gui update 77", "saver update 77"]);
    }

    /// Batocera's clock and indicators off (they are on by default), for
    /// the tests counting draw calls.
    fn overlays_off() {
        settings::set_bool("DrawClock", false);
        settings::set_bool("ShowControllerActivity", false);
        settings::set_bool("ShowNetworkIndicator", false);
        settings::set_string("ShowBattery", "");
        settings::set_bool("VolumePopup", false);
        window_overlays::refresh();
    }

    #[test]
    fn overlays_draw_above_the_help_and_cost_nothing_when_off() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        overlays_off();
        assert!(init());
        assert!(!window_overlays::is_active());
        window::update(16);
        window::render();
        let without = rec.frame().len();

        // Batocera's default: the clock at the bottom right
        settings::set_bool("DrawClock", true);
        window_overlays::refresh();
        window::update(16);
        window::render();
        let frame = rec.frame();
        assert_eq!(frame.len(), without + 1);
        assert!(frame.last().unwrap().verts[0].pos.x > 1280.0 * 0.9);
        overlays_off();
    }

    #[test]
    fn framerate_box_follows_the_setting() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        assert!(init());
        settings::set_bool("DrawFramerate", true);
        update(300);
        assert!(with(|w| w.frame_data_text.is_some()));
        assert!(fps_overlay::is_built());
        settings::set_bool("DrawFramerate", false);
        update(300);
        assert!(with(|w| w.frame_data_text.is_none()));
        assert!(!fps_overlay::is_built());
    }

    #[test]
    fn nothing_is_drawn_under_an_opaque_screensaver() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        assert!(init());
        let log = Log::default();
        let _bottom = push("bottom", &log, &[("a", "select")]);
        let saver = Rc::new(RefCell::new(FakeSaver {
            log: log.clone(),
            active: true,
            consume: false,
            hides: false,
        }));
        window::set_screen_saver(saver.clone());
        settings::set_int("ScreenSaverTime", 1000);
        with(|w| w.time_since_last_input = 1000);
        window::render();
        assert_eq!(take(&log), ["bottom render", "bottom ss-on", "saver start"]);
        // a screensaver that does not cover the screen (dim): drawn under it
        window::render();
        assert_eq!(take(&log), ["bottom render"]);
        let dim = rec.frame().len();
        // an opaque one: neither the GUIs nor the help are drawn, the GUIs
        // are still updated
        saver.borrow_mut().hides = true;
        window::render();
        assert!(take(&log).is_empty());
        assert!(rec.frame().len() < dim);
        update(16);
        let updated = take(&log);
        assert!(
            updated.iter().any(|l| l == "bottom update 16"),
            "{updated:?}"
        );
        // drawn again once it no longer hides them
        saver.borrow_mut().hides = false;
        window::render();
        assert_eq!(take(&log), ["bottom render"]);
        settings::set_int("ScreenSaverTime", 5 * settings::ONE_MINUTE_IN_MS);
    }

    #[test]
    fn render_layers_screensaver_and_sleep() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        assert!(init());
        let log = Log::default();
        let bottom = push("bottom", &log, &[]);
        window::render();
        assert_eq!(take(&log), ["bottom render"]);
        let _top = push("top", &log, &[]);
        window::render();
        assert_eq!(take(&log), ["bottom render", "top render"]);
        // the background overlay sits between bottom and top
        let frame = rec.frame();
        assert!(frame.iter().any(|c| c.texture.is_some()));

        window::set_screen_saver(Rc::new(RefCell::new(FakeSaver {
            log: log.clone(),
            active: false,
            consume: false,
            hides: false,
        })));
        settings::set_int("ScreenSaverTime", 1000);
        settings::set_int("SystemSleepTime", 2000);
        with(|w| w.time_since_last_input = 999);
        window::render();
        assert_eq!(take(&log), ["bottom render", "top render"]);
        with(|w| w.time_since_last_input = 1000);
        window::render();
        assert_eq!(
            take(&log),
            [
                "bottom render",
                "top render",
                "bottom ss-on",
                "top ss-on",
                "saver start"
            ]
        );
        // a processing GUI prevents sleep
        bottom.borrow_mut().processing = true;
        with(|w| w.time_since_last_input = 2000);
        window::render();
        assert!(!window::is_sleeping());
        bottom.borrow_mut().processing = false;
        window::set_allow_sleep(false);
        window::render();
        assert!(!window::is_sleeping());
        window::set_allow_sleep(true);
        take(&log);
        window::render();
        assert!(window::is_sleeping());
        // onSleep stops the screensaver once the sleep scripts succeeded
        assert_eq!(take(&log), ["bottom render", "top render", "saver stop"]);
        assert!(!with(|w| w.render_screen_saver));

        settings::set_int("ScreenSaverTime", 5 * settings::ONE_MINUTE_IN_MS);
        settings::set_int("SystemSleepTime", 0);

        deinit();
        assert_eq!(take(&log), ["bottom hide", "top hide"]);
    }

    /// Every source of change of the window asks for the next frame (see
    /// `frame_elision`).
    #[test]
    fn window_changes_ask_for_a_frame() {
        use crate::core::frame_elision::{clear_request, is_requested};
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        assert!(init());
        assert!(is_requested(), "a new display");
        let log = Log::default();
        let cfg = keyboard();
        let asks = |what: &str, f: &mut dyn FnMut()| {
            clear_request();
            f();
            assert!(is_requested(), "{what}");
        };
        let gui = push("gui", &log, &[]);
        asks("push", &mut || {
            push("other", &log, &[]);
        });
        let id = gui.borrow().id();
        asks("remove", &mut || window::remove_gui(id));
        asks("input", &mut || window::input(&cfg, key(SDLK_a, 1)));
        asks("text input", &mut || window::text_input("a"));
        asks("deferred call", &mut || {
            window::defer(|| {});
            window::flush_deferred();
        });
        asks("help prompts", &mut || {
            window::set_help_prompts(&[p("a", "select")], &HelpStyle::default());
        });
        asks("posted work", &mut || {
            let ui = window::ui_thread();
            std::thread::spawn(move || ui.post(|| {})).join().unwrap();
            clear_request();
            window::update(16);
        });
        asks("toast", &mut || {
            window::display_notification_message("toast", 1000);
            window::update(16);
            window::update(16);
        });
        stop_notification_popups();
        // nothing changed: no request
        clear_request();
        window::update(16);
        assert!(!is_requested());

        // the screensaver
        window::set_screen_saver(Rc::new(RefCell::new(FakeSaver {
            log: log.clone(),
            active: false,
            consume: false,
            hides: false,
        })));
        settings::set_int("ScreenSaverTime", 1000);
        with(|w| w.time_since_last_input = 999);
        assert!(!window::render_due());
        with(|w| w.time_since_last_input = 1000);
        assert!(window::render_due(), "the screensaver starts in render");
        asks("screensaver start", &mut || start_screen_saver(None));
        assert!(!window::render_due());
        asks("screensaver stop", &mut || {
            cancel_screen_saver();
        });
        // sleep
        settings::set_int("SystemSleepTime", 2000);
        start_screen_saver(None);
        with(|w| w.time_since_last_input = 2000);
        assert!(window::render_due(), "the window sleeps in render");
        asks("sleep", &mut window::render);
        assert!(window::is_sleeping());
        assert!(!window::render_due());
        asks("wake", &mut || window::input(&cfg, key(SDLK_a, 1)));

        settings::set_int("ScreenSaverTime", 5 * settings::ONE_MINUTE_IN_MS);
        settings::set_int("SystemSleepTime", 0);
        deinit();
    }

    #[test]
    fn init_needs_a_renderer() {
        assert!(!init());
    }

    #[test]
    fn loading_screen_layout() {
        let _lock = test_util::settings_lock();
        let _home = plain_home();
        let rec = Recorder::install(1280, 720);
        assert!(init());
        render_loading_screen("LOADING", 0.5, 255);
        let frame = rec.0.borrow_mut().pop().unwrap();
        let rect = |i: usize| {
            let v = &frame[i].verts;
            (v[0].pos.x, v[0].pos.y, v[3].pos.x, v[3].pos.y, v[0].col)
        };
        assert_eq!(rect(0), (0.0, 0.0, 1280.0, 720.0, 0x000000FF));
        // y = 720 - 720 * 3 * 0.04 = 633.6, h = 28.8
        assert_eq!(rect(1), (320.0, 634.0, 960.0, 662.0, 0x252525FF));
        assert_eq!(rect(2), (320.0, 634.0, 640.0, 662.0, 0x006C9EFF));
        // the splash, 60% of the screen width, then the text glyphs
        let splash = &frame[3].verts;
        assert_eq!(splash[3].pos.x - splash[0].pos.x, 768.0);
        assert!(frame.len() > 4);
        let text_y = frame[4]
            .verts
            .iter()
            .map(|v| v.pos.y)
            .fold(f32::MAX, f32::min);
        assert!(text_y >= 561.0, "{text_y}");
    }

    // Batocera additions ------------------------------------------------------

    /// A temporary home without theme sets, and no alternate splash picture.
    fn plain_home() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::set_home_path(dir.path().to_str().unwrap());
        settings::set_string("AlternateSplashScreen", "");
        dir
    }

    #[test]
    fn retropie_loading_screen_is_es_and_closed_by_the_main_loop() {
        let _lock = test_util::settings_lock();
        let _home = plain_home();
        let rec = Recorder::install(1280, 720);
        assert!(init());
        render_loading_screen("LOADING", 0.5, 255);
        assert!(matches!(with(|w| w.splash.as_ref().map(|_| ())), Some(())));
        assert!(with(|w| matches!(w.splash, Some(SplashState::Es(_)))));
        let frames = rec.0.borrow().len();
        // the same screen is not drawn again; the logo is kept
        render_loading_screen("LOADING", 0.5, 255);
        assert_eq!(rec.0.borrow().len(), frames);
        render_loading_screen("LOADING", 0.75, 255);
        assert_eq!(rec.0.borrow().len(), frames + 1);
        assert!(with(|w| matches!(
            &w.splash,
            Some(SplashState::Es(screen)) if screen.logo.is_some()
        )));
        render_loading_screen("LOADING", 0.5, 255);
        let frame = rec.0.borrow_mut().pop().unwrap();
        // ES's own bar colors
        assert_eq!(frame[1].verts[0].col, 0x252525FF);
        assert_eq!(frame[2].verts[0].col, 0x006C9EFF);
        window::render();
        assert!(with(|w| w.splash.is_none()));
    }

    #[test]
    fn an_alternate_picture_shows_batocera_splash() {
        let _lock = test_util::settings_lock();
        let home = plain_home();
        let rec = Recorder::install(1280, 720);
        assert!(init());
        let picture = home.path().join("boot.svg");
        std::fs::copy(
            resource_manager::get_resource_path(":/splash.svg"),
            &picture,
        )
        .unwrap();
        settings::set_string("AlternateSplashScreen", picture.to_str().unwrap());
        render_loading_screen("Loading system config...", 0.25, 255);
        assert!(with(|w| matches!(
            w.splash,
            Some(SplashState::Splash { loading: true, .. })
        )));
        let frame = rec.0.borrow_mut().pop().unwrap();
        assert_eq!(frame[0].verts[0].col, 0x000000FF);
        // the picture covers the screen, the bar is Batocera's red one
        let p = &frame[1].verts;
        assert!(p[3].pos.x - p[0].pos.x >= 1280.0);
        assert_eq!(frame[3].verts[0].col, 0xDF1010FF);
        // the next step reuses the splash
        render_loading_screen("Loading gamelists", 0.5, 255);
        rec.0.borrow_mut().pop();
        window::render();
        assert!(with(|w| w.splash.is_none()));
        settings::set_string("AlternateSplashScreen", "");
    }

    #[test]
    fn launch_splash_stays_until_closed() {
        let _lock = test_util::settings_lock();
        let _home = plain_home();
        let rec = Recorder::install(1280, 720);
        assert!(init());
        set_custom_splash_screen("/no/such/image.png", "Sonic");
        window::render();
        rec.0.borrow_mut().clear();
        render_splash_screen(0.5, false);
        renderer::swap_buffers();
        let frame = rec.0.borrow_mut().pop().unwrap();
        assert_eq!(frame[0].verts[0].col, 0x0000007F);
        assert!(frame.len() > 2);
        close_splash_screen();
        render_splash_screen(1.0, false);
        renderer::swap_buffers();
        assert!(rec.0.borrow_mut().pop().unwrap().is_empty());

        // no launch splash while the window hides during games
        settings::set_bool("HideWindow", true);
        set_custom_splash_screen("", "Sonic");
        assert!(with(|w| w.splash.is_none()));
        settings::set_bool("HideWindow", false);
    }

    #[test]
    fn toast_durations_default_to_the_titles_time_setting() {
        let _lock = test_util::settings_lock();
        let durations = |setting: i32| {
            settings::set_int("audio.display_titles_time", setting);
            let ui = window::ui_thread();
            ui.display_notification_message("a", 0);
            ui.display_notification_message("b", -1);
            ui.display_notification_message("c", 1500);
            let posted = window::take_posted().unwrap();
            posted.messages.iter().map(|m| m.1).collect::<Vec<_>>()
        };
        assert_eq!(durations(10), [10_000, 10_000, 1500]);
        assert_eq!(durations(5), [5000, 5000, 1500]);
        assert_eq!(durations(2), [10_000, 10_000, 1500]);
        assert_eq!(durations(121), [10_000, 10_000, 1500]);
        assert_eq!(durations(120), [120_000, 120_000, 1500]);
        settings::set_int("audio.display_titles_time", 10);
    }

    #[test]
    fn posted_functions_run_on_the_ui_thread_in_order() {
        let _lock = test_util::settings_lock();
        let ui = window::ui_thread();
        let log: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let container = crate::core::gui_component::BasicComponent::default().id();
        let ui_id = std::thread::current().id();
        {
            let log = log.clone();
            std::thread::spawn(move || {
                for i in 0..3 {
                    let log = log.clone();
                    ui.post(move || {
                        assert_eq!(std::thread::current().id(), ui_id);
                        log.lock().unwrap().push(format!("f{i}"));
                    });
                }
                let log2 = log.clone();
                ui.post_for(container, move || log2.lock().unwrap().push("gone".into()));
            })
            .join()
            .unwrap();
        }
        assert!(log.lock().unwrap().is_empty());
        window::unregister_posted_functions(container);
        window::update(16);
        assert_eq!(*log.lock().unwrap(), ["f0", "f1", "f2"]);
        // nothing queued: no lock taken, nothing run
        assert!(window::take_posted().is_none());
    }

    #[test]
    fn toasts_stack_one_per_update_and_hold_only_while_animating() {
        use crate::core::components::video_component::set_test_ticks;
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        settings::set_string("PowerSaverMode", "instant");
        power_saver::init();
        assert!(init());

        let ui = window::ui_thread();
        std::thread::spawn(move || {
            ui.display_notification_message("first", 2000);
            ui.display_notification_message("second", 0);
        })
        .join()
        .unwrap();

        set_test_ticks(Some(10_000));
        window::update(16);
        assert_eq!(with(|w| w.notification_popups.len()), 1);
        // fading in: the loop must not sleep
        assert!(!power_saver::get_state());
        window::update(16);
        let (first, second) = with(|w| {
            (
                w.notification_popups[0].clone(),
                w.notification_popups[1].clone(),
            )
        });
        assert_eq!(first.borrow().message(), "first");
        assert_eq!(second.borrow().message(), "second");
        let y0 = first.borrow().get_position().y;
        assert_eq!(y0, 720.0 * 0.02);
        let pad = (720.0f32 * 0.02) as i32 as f32;
        assert_eq!(
            second.borrow().get_position().y,
            y0 + first.borrow().get_size().y + pad
        );

        // both static: released, woken when the first starts fading out
        set_test_ticks(Some(10_500));
        window::update(16);
        assert!(power_saver::get_state());
        let timeout = power_saver::get_timeout();
        assert!((0..=2000 - 250 - 500).contains(&timeout), "{timeout}");

        // the first fades out: held again, the second slides up
        set_test_ticks(Some(11_875));
        window::update(16);
        assert!(!power_saver::get_state());
        assert!(first.borrow().get_fade_out() > 0.0);
        let y1 = second.borrow().get_position().y;
        assert!(y1 < y0 + first.borrow().get_size().y + pad, "{y1}");

        // the first is gone, the second keeps its 10 s
        set_test_ticks(Some(12_100));
        window::update(16);
        assert_eq!(with(|w| w.notification_popups.len()), 1);
        assert_eq!(second.borrow().get_position().y, y0);
        assert!(power_saver::get_state());

        stop_notification_popups();
        assert!(with(|w| w.notification_popups.is_empty()));
        assert!(power_saver::get_state());
        set_test_ticks(None);
    }

    #[test]
    fn a_song_title_replaces_the_previous_ones() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        assert!(init());
        let icon = crate::core::audio_manager::SONG_TITLE_ICON;
        let messages = || {
            with(|w| {
                w.notification_popups
                    .iter()
                    .map(|p| p.borrow().message().to_owned())
                    .collect::<Vec<_>>()
            })
        };
        window::display_notification_message(&format!("{icon}  First"), -1);
        window::display_notification_message("hello", 4000);
        window::display_notification_message(&format!("{icon}  Second"), -1);
        // an icon inside a message is not a song title
        window::display_notification_message(&format!("x {icon}"), 4000);
        // one message per update
        for _ in 0..3 {
            window::update(16);
        }
        assert_eq!(messages(), ["hello".to_owned(), format!("{icon}  Second")]);
        window::update(16);
        assert_eq!(
            messages(),
            [
                "hello".to_owned(),
                format!("{icon}  Second"),
                format!("x {icon}")
            ]
        );

        // the next title also removes the toasts that contain the icon
        window::display_notification_message(&format!("{icon}  Third"), -1);
        window::update(16);
        assert_eq!(messages(), ["hello".to_owned(), format!("{icon}  Third")]);
        stop_notification_popups();
    }

    #[test]
    fn toasts_and_cards_render_above_the_guis_but_not_the_screensaver() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        overlays_off();
        assert!(init());
        window::display_notification_message("hello", 4000);
        let card = window::create_async_notification_component(true);
        card.update_title("SCRAPING");
        window::update(16);
        assert_eq!(with(|w| w.async_notifications.len()), 1);
        window::render();
        let frame = rec.frame();
        assert!(!frame.is_empty());

        // the card sits at the top right, sliding in from the right
        let c = with(|w| w.async_notifications[0].clone());
        let (x, size) = (c.borrow().get_position().x, c.borrow().get_size());
        assert!(x >= 1280.0 * 0.99 - size.x);

        with(|w| w.render_screen_saver = true);
        window::render();
        assert!(rec.frame().is_empty());
        with(|w| w.render_screen_saver = false);

        // closing: the card slides out, then goes
        card.close();
        for _ in 0..40 {
            window::update(16);
            window::render();
            rec.frame();
        }
        assert!(with(|w| w.async_notifications.is_empty()));
        stop_notification_popups();
    }

    #[test]
    fn reboot_required_shows_a_toast_or_quits() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        assert!(init());
        settings::set_bool("ExitOnRebootRequired", false);
        window::reboot_required(true);
        window::update(16);
        let message = with(|w| w.notification_popups[0].borrow().message().to_owned());
        assert_eq!(message, window::REBOOT_REQUIRED_MESSAGE);
        assert!(!crate::core::platform::take_pushed_quit_event());
        stop_notification_popups();

        settings::set_bool("ExitOnRebootRequired", true);
        window::reboot_required(false);
        assert!(!crate::core::platform::take_pushed_quit_event());
        window::update(16);
        stop_notification_popups();
        window::reboot_required(true);
        assert!(crate::core::platform::take_pushed_quit_event());
        window::update(16);
        assert!(with(|w| w.notification_popups.is_empty()));
    }

    /// A backend that can read its frame back (the software renderer's
    /// ability), counting the read-backs.
    #[derive(Clone, Default)]
    struct Capturing {
        frames: Rc<RefCell<Vec<Vec<renderer::DrawCmd>>>>,
        captures: Rc<std::cell::Cell<usize>>,
    }

    impl renderer::Backend for Capturing {
        fn render(&mut self, cmds: &[renderer::DrawCmd], _force: bool) {
            self.frames.borrow_mut().push(cmds.to_vec());
        }
        fn capture_frame(&mut self, f: &mut dyn FnMut(&[u32], i32, i32)) -> bool {
            self.captures.set(self.captures.get() + 1);
            f(&vec![0xFF20_4060; 64 * 36], 64, 36);
            true
        }
    }

    impl Capturing {
        fn install() -> Self {
            let backend = Self::default();
            renderer::init(
                renderer::Geometry {
                    window_width: 64,
                    window_height: 36,
                    screen_width: 64,
                    screen_height: 36,
                    ..renderer::Geometry::default()
                },
                Box::new(backend.clone()),
            );
            backend
        }

        fn frame(&self) -> Vec<renderer::DrawCmd> {
            renderer::swap_buffers();
            self.frames.borrow_mut().pop().unwrap_or_default()
        }
    }

    fn fade_theme(shader: &str) -> Rc<crate::core::theme_data::ThemeData> {
        test_util::theme_batocera(&format!(
            "<view name=\"menu\"><menuBackground name=\"menubg\">\
             <fadeShader>{shader}</fadeShader></menuBackground></view>"
        ))
    }

    #[test]
    fn a_fade_shader_replaces_the_bottom_gui_while_a_menu_is_open() {
        use crate::core::theme_data::menu;
        let _lock = test_util::settings_lock();
        let backend = Capturing::install();
        assert!(init());
        let log = Log::default();
        menu::set_default_theme(Some(fade_theme(":/shaders/kawase_blur_5pass.glslp")));

        let _bottom = push("bottom", &log, &[]);
        window::render();
        assert_eq!(take(&log), ["bottom render"]);
        assert!(!with(|w| w.menu_background.is_active()));

        // a menu opens: the frozen frame is processed once and drawn
        // instead of the bottom GUI
        let top = push("top", &log, &[]);
        window::render();
        assert_eq!(take(&log), ["top render"]);
        assert_eq!(backend.captures.get(), 1);
        assert!(with(|w| w.menu_background.is_active()));
        assert!(with(|w| w.menu_background.mem_usage()) > 0);
        let frame = backend.frame();
        assert!(frame.first().is_some_and(|c| c.texture.is_some()));

        // kept while menus open and close above it
        let popup = push("popup", &log, &[]);
        window::render();
        assert_eq!(take(&log), ["popup render"]);
        window::remove_gui(popup.borrow().id());
        window::flush_deferred();
        window::render();
        assert_eq!(take(&log), ["top render"]);
        assert_eq!(backend.captures.get(), 1);

        // a theme change computes it again
        menu::set_default_theme(Some(fade_theme(":/shaders/negative.glsl")));
        window::render();
        assert_eq!(take(&log), ["top render"]);
        assert_eq!(backend.captures.get(), 2);

        // back to one GUI: dropped
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        window::render();
        assert_eq!(take(&log), ["bottom render"]);
        assert!(!with(|w| w.menu_background.is_active()));
        assert_eq!(with(|w| w.menu_background.mem_usage()), 0);

        // a shader the software renderer does not run: ES's rendering
        menu::set_default_theme(Some(fade_theme(":/shaders/crt.glsl")));
        let _top = push("top", &log, &[]);
        window::render();
        assert_eq!(take(&log), ["bottom render", "top render"]);
        assert_eq!(backend.captures.get(), 2);

        // RetroPie themes (no menu theme): ES's rendering, nothing read back
        menu::set_default_theme(None);
        window::render();
        assert_eq!(take(&log), ["bottom render", "top render"]);
        assert_eq!(backend.captures.get(), 2);
        assert!(!with(|w| w.menu_background.is_active()));

        // deinit drops it
        menu::set_default_theme(Some(fade_theme(":/shaders/kawase_blur_5pass.glslp")));
        window::render();
        assert!(with(|w| w.menu_background.is_active()));
        deinit();
        assert!(!with(|w| w.menu_background.is_active()));
        menu::set_default_theme(None);
    }

    #[test]
    fn screen_view_extras_render_above_the_guis() {
        let _lock = test_util::settings_lock();
        let backend = Capturing::install();
        overlays_off();
        assert!(init());
        let log = Log::default();
        let _bottom = push("bottom", &log, &[]);
        window::render();
        let without = backend.frame().len();

        let theme = test_util::theme_batocera(
            "<view name=\"screen\">\
             <rectangle name=\"r\" extra=\"true\"><pos>0 0</pos><size>0.5 0.5</size>\
             <color>FF0000FF</color></rectangle></view>",
        );
        window::on_theme_changed(Some(&theme));
        assert_eq!(with(|w| w.screen_extras.len()), 1);
        window::update(16);
        window::render();
        let frame = backend.frame();
        assert_eq!(frame.len(), without + 1);
        // last: above the GUIs and the help
        let last = frame.last().unwrap();
        assert_eq!(last.verts[0].col, 0xFF0000FF);

        // hidden by the screensaver
        with(|w| w.render_screen_saver = true);
        window::render();
        assert_eq!(backend.frame().len(), without);
        with(|w| w.render_screen_saver = false);

        // RetroPie themes and no theme have none
        window::on_theme_changed(None);
        assert!(with(|w| w.screen_extras.is_empty()));
        window::render();
        assert_eq!(backend.frame().len(), without);
    }

    #[test]
    fn default_fonts_follow_the_fallback_chain() {
        use crate::core::resources::font::set_batocera_theme_fonts;

        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        overlays_off();
        set_batocera_theme_fonts(false);
        assert!(init());
        let es = with(|w| w.default_fonts.clone());
        assert_eq!(es.len(), 3);

        // the same chain (a RetroPie theme): the same fonts
        window::on_theme_changed(None);
        let same = with(|w| w.default_fonts.clone());
        assert!(es.iter().zip(&same).all(|(a, b)| Rc::ptr_eq(a, b)));

        // a Batocera theme (the view controller switches the chain first):
        // the fonts of Batocera's chain, at the same sizes
        set_batocera_theme_fonts(true);
        window::on_theme_changed(Some(&test_util::theme_batocera("")));
        let batocera = with(|w| w.default_fonts.clone());
        for (a, b) in es.iter().zip(&batocera) {
            assert!(!Rc::ptr_eq(a, b));
            assert!(b.has_current_fallback_fonts() && !a.has_current_fallback_fonts());
            assert_eq!(a.get_size(), b.get_size());
        }

        set_batocera_theme_fonts(false);
        window::on_theme_changed(None);
        let back = with(|w| w.default_fonts.clone());
        assert!(es.iter().zip(&back).all(|(a, b)| Rc::ptr_eq(a, b)));
        deinit();
    }

    /// A screensaver that suspends the system when it starts (Batocera's
    /// "suspend"): it asks the window to end it.
    struct SuspendingSaver(Log);

    impl ScreenSaver for SuspendingSaver {
        fn start_screen_saver(&mut self, _system: Option<SystemDataRef>) {
            self.0.borrow_mut().push("suspend".into());
            window::defer(cancel_screen_saver_after_suspend);
        }
        fn stop_screen_saver(&mut self, _to_resume: bool) {
            self.0.borrow_mut().push("saver stop".into());
        }
        fn render_screen_saver(&mut self) {}
        fn allow_sleep(&mut self) -> bool {
            true
        }
        fn update(&mut self, _delta_time: i32) {}
        fn is_screen_saver_active(&mut self) -> bool {
            false
        }
        fn get_current_game(&mut self) -> Option<FileDataRef> {
            None
        }
        fn select_game(&mut self, _launch: bool) {}
        fn input_during_screensaver(&mut self, _config: &InputConfig, _input: Input) -> bool {
            false
        }
        fn hides_screen(&mut self) -> bool {
            false
        }
    }

    #[test]
    fn a_suspend_ends_the_screensaver_and_restarts_the_idle_time() {
        let _lock = test_util::settings_lock();
        let _rec = Recorder::install(1280, 720);
        assert!(init());
        let log = Log::default();
        let _bottom = push("bottom", &log, &[]);
        window::set_screen_saver(Rc::new(RefCell::new(SuspendingSaver(log.clone()))));
        settings::set_int("ScreenSaverTime", 1000);
        with(|w| w.time_since_last_input = 1000);
        window::render();
        window::flush_deferred();
        assert!(!with(|w| w.render_screen_saver));
        assert_eq!(with(|w| w.time_since_last_input), 0);
        let events = take(&log);
        assert_eq!(
            events.iter().filter(|l| *l == "suspend").count(),
            1,
            "{events:?}"
        );
        assert!(events.iter().any(|l| l == "saver stop"), "{events:?}");
        // not started (and suspended) again at the next frame
        window::render();
        assert!(!take(&log).iter().any(|l| l == "suspend"));
        settings::set_int("ScreenSaverTime", 5 * settings::ONE_MINUTE_IN_MS);
    }
}

#[cfg(test)]
mod sinden_tests {
    //! Batocera: the UI inside a light gun's Sinden border.

    #![allow(
        clippy::cast_precision_loss,
        reason = "test screens: small pixel counts"
    )]

    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::gui_component::{self as gc, GuiComponentBase};
    use crate::core::gun_manager::{self, BorderSettings};
    use crate::core::renderer::{DrawCmd, Rect};
    use crate::core::system_conf;
    use crate::core::window;

    /// A GUI covering the screen with one color, with a help prompt (the
    /// help bar is drawn after the border).
    struct Painter {
        base: GuiComponentBase,
    }

    impl GuiComponent for Painter {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
        fn render(&mut self, parent_trans: &Transform) {
            renderer::set_matrix(parent_trans);
            let (w, h) = (renderer::get_screen_width(), renderer::get_screen_height());
            renderer::draw_rect(0.0, 0.0, w as f32, h as f32, 0x1234_56FF, 0x1234_56FF);
        }
        fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
            vec![("a".to_owned(), "select".to_owned())]
        }
    }

    fn corners(c: &DrawCmd) -> (f32, f32, f32, f32) {
        let (a, b) = (c.verts[0].pos, c.verts[3].pos);
        (a.x, a.y, b.x - a.x, b.y - a.y)
    }

    /// Where the border's eight rectangles are in `frame`.
    fn border_at(frame: &[DrawCmd], rects: &[gun_manager::BorderRect]) -> usize {
        (0..frame.len().saturating_sub(7))
            .find(|&i| {
                rects
                    .iter()
                    .zip(&frame[i..])
                    .all(|(r, c)| corners(c) == (r.0, r.1, r.2, r.3))
            })
            .expect("the border is drawn")
    }

    fn mode(size: &str, ratio: &str, bordersmode: &str) {
        system_conf::set("controllers.guns.borderssize", size);
        system_conf::set("controllers.guns.bordersratio", ratio);
        system_conf::set("controllers.guns.bordersmode", bordersmode);
        gun_manager::reload_settings();
    }

    /// Batocera's clock and indicators off, as the window's other tests.
    fn overlays_off() {
        settings::set_bool("DrawClock", false);
        settings::set_bool("ShowControllerActivity", false);
        settings::set_bool("ShowNetworkIndicator", false);
        settings::set_string("ShowBattery", "");
        settings::set_bool("VolumePopup", false);
        window_overlays::refresh();
    }

    /// The GUIs and the help bar are drawn on the screen's layout shrunk
    /// into the border (thin: 13 pixels, medium: 26, big: 13 + 26, 4:3:
    /// the 4:3 frame's inside), the border itself on the whole screen;
    /// without a border, the frame is exactly the one before.
    #[test]
    #[allow(clippy::float_cmp)]
    fn the_ui_is_shrunk_inside_a_sinden_border() {
        let _lock = test_util::settings_lock();
        let rec = Recorder::install(1280, 720);
        overlays_off();
        assert!(init());
        let painter = gc::make(Painter {
            base: GuiComponentBase::new(),
        });
        window::push_gui(gc::as_ref(&painter));
        window::flush_deferred();
        mode("", "", "");
        let bits = |c: &DrawCmd| {
            c.verts
                .iter()
                .map(|v| (v.pos.x.to_bits(), v.pos.y.to_bits(), v.col))
                .collect::<Vec<_>>()
        };
        let same = |a: &[DrawCmd], b: &[DrawCmd]| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(a, b)| (bits(a), a.clip, a.bounds) == (bits(b), b.clip, b.bounds))
        };
        // the help's icons load on the helper thread, then fade in: wait
        // until two frames in a row are the same and no icon is still
        // transparent (an icon not loaded yet keeps alpha 0 for as long as
        // its loading takes: a slow machine, qemu, under load)
        let shown = |frame: &[DrawCmd]| {
            frame
                .iter()
                .filter(|c| c.texture.is_some())
                .all(|c| c.verts.iter().all(|v| v.col & 0xFF != 0))
        };
        window::render();
        let mut plain = rec.frame();
        let start = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            window::render();
            let next = rec.frame();
            let settled = same(&plain, &next) && shown(&next);
            plain = next;
            if settled || start.elapsed() > std::time::Duration::from_secs(30) {
                break;
            }
        }
        assert_eq!(corners(&plain[0]), (0.0, 0.0, 1280.0, 720.0));

        for (size, ratio, margin) in [
            ("thin", "", (13, 13)),
            ("", "", (26, 26)),
            ("big", "", (39, 39)),
            ("", "4:3", (160 + 26, 26)),
        ] {
            mode(size, ratio, "force");
            window::render();
            let framed = rec.frame();
            let what = format!("size {size:?}, ratio {ratio:?}");
            let settings = BorderSettings {
                size: size.to_owned(),
                color: String::new(),
                ratio: ratio.to_owned(),
            };
            let (rects, m) = gun_manager::sinden_border_rects(1280, 720, &settings);
            assert_eq!(m, margin, "{what}");
            let inside = Rect::new(m.0, m.1, 1280 - 2 * m.0, 720 - 2 * m.1);
            // the view, scaled into the inside
            let (left, top, width, height) = corners(&framed[0]);
            assert_eq!((left, top), (m.0 as f32, m.1 as f32), "{what}");
            assert!((left + width - (1280 - m.0) as f32).abs() < 1e-3, "{what}");
            assert!((top + height - (720 - m.1) as f32).abs() < 1e-3, "{what}");
            assert_eq!(framed[0].bounds, inside, "{what}");
            // the border on the whole screen, then the help bar inside it
            let at = border_at(&framed, &rects);
            assert_eq!(framed.len(), plain.len() + rects.len(), "{what}");
            for (i, c) in framed.iter().enumerate() {
                if (at..at + rects.len()).contains(&i) {
                    assert_eq!(c.clip, Rect::new(0, 0, 1280, 720), "{what}");
                } else {
                    assert_eq!(c.bounds.intersect(&inside), c.bounds, "{what}: {i}");
                }
            }
            assert!(at + rects.len() < framed.len(), "{what}: the help after it");
            // the margin stays between frames (the hit tests see it)
            assert_eq!(renderer::screen_margin(), m, "{what}");
        }

        // no border: the frame of before, bit for bit
        mode("", "", "");
        window::render();
        let again = rec.frame();
        assert_eq!(renderer::screen_margin(), (0, 0));
        assert_eq!(again.len(), plain.len());
        for (a, b) in plain.iter().zip(&again) {
            assert_eq!((bits(a), a.clip, a.bounds), (bits(b), b.clip, b.bounds));
        }

        // "gameonly": no border without a gun needing it, and no margin
        mode("", "", "gameonly");
        window::render();
        assert_eq!(rec.frame().len(), plain.len());
        assert_eq!(renderer::screen_margin(), (0, 0));
        mode("", "", "");
        window::remove_gui(painter.borrow().id());
        window::flush_deferred();
    }
}
