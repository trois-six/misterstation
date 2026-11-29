//! Batocera's mouse and touch input (I8), re-implemented from its
//! behavior: the mouse half of `Window` (`hitTest`, `processMouseMove`,
//! `processMouseButton`, `processMouseWheel`, the mouse capture, the
//! pointer hidden 5 s after the last move) and `GuiComponent`'s defaults
//! (`hitTest`, `onMouseClick` running the theme's `onclick` action,
//! `onAction` handed to the parent). Not an ES file: RetroPie's ES has no
//! mouse input.
//!
//! # How a pointer event is dispatched
//!
//! * **Hit test**: the top GUI (then the help bar) is walked from the
//!   root; each visible component whose screen rectangle
//!   ([`screen_rect`]) holds the point is added to the hits, before its
//!   children, and told when the pointer enters, moves over and leaves it
//!   ([`GuiComponent::hit_test`]). Components with parts of their own (a
//!   list's rows, the system carousel) override the test.
//! * **Move**: the component holding the mouse capture, or every hit from
//!   the last (deepest) to the first, gets `on_mouse_move`.
//! * **Button**: the capture, or the hits from the last until one takes
//!   it (`on_mouse_click`). A component without its own handler takes
//!   button 1 when its theme element has an `onclick` action: it captures
//!   the mouse on the press and runs the action on the release if the
//!   pointer is still over it ([`GuiComponent::on_action`], tried on the
//!   component then on each component above it in the hit path, as
//!   Batocera hands it to `getParent()`). A button nobody takes is an
//!   input of the mouse's fixed configuration (`DEVICE_MOUSE`: button 1
//!   is OK, 3 is BACK), see `input_manager`.
//! * **Wheel**: the capture, or the hits from the last until one uses it.
//!
//! # Cost
//!
//! Nothing happens without a pointer device: no state beyond this
//! module's thread-local (a few words), no timer. Motions are coalesced:
//! a burst of moves is one hit test, at the next frame
//! ([`flush_motion`]), or before the next button or wheel event. Showing
//! the pointer arms one [`power_saver::wake_in`] to hide it 5 s later.
//! The platform's pointer is used where there is one (SDL, the desktop
//! window); without one (the framebuffer) Batocera's `cursor.png` is
//! drawn while it shows.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::components::theme_ext;
use super::frame_elision;
use super::gui_component::{ComponentId, ComponentRef, GuiComponent};
use super::math::{Transform, Vec2, round};
use super::power_saver;
use super::renderer::{self, Geometry, Vertex};

use super::resources::texture_resource::TextureResource;
use super::window;

/// `Renderer::Rect` as `Renderer::getScreenRect` computes it: the
/// transform's translation and the size scaled by its axes, rounded (a
/// rotation is ignored, as in Batocera).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl ScreenRect {
    /// `Rect::contains`: the right and bottom edges are inside.
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// `Renderer::getScreenRect(transform, size, viewPort = true)`, what the
/// hit tests compare the pointer with: [`layout_rect`] in the pixels
/// showing it, inside a Sinden border's screen margin (Batocera's
/// `screenToviewport`, see [`renderer::set_screen_margin`]); the pointer
/// stays in the screen's pixels, so a gun's shot hits what is drawn
/// where it aims.
pub fn screen_rect(trans: &Transform, size: Vec2) -> ScreenRect {
    let r = layout_rect(trans, size);
    let m = renderer::to_viewport(renderer::Rect::new(r.x, r.y, r.w, r.h));
    ScreenRect {
        x: m.x,
        y: m.y,
        w: m.w,
        h: m.h,
    }
}

/// `Renderer::getScreenRect(transform, size)`: the rectangle on the screen
/// as laid out (before a screen margin's scale).
#[must_use]
pub fn layout_rect(trans: &Transform, size: Vec2) -> ScreenRect {
    let t = trans.translation();
    ScreenRect {
        x: round(t.x) as i32,
        y: round(t.y) as i32,
        w: round(size.x * trans.m[0]) as i32,
        h: round(size.y * trans.m[5]) as i32,
    }
}

/// The point of the screen, as laid out, shown at pixel `(x, y)`: `(x,
/// y)` itself without a screen margin (see [`renderer::set_screen_margin`]).
#[must_use]
#[allow(clippy::cast_precision_loss, reason = "screen pixels, far below 2^24")]
pub fn layout_point(x: i32, y: i32) -> Vec2 {
    let (fx, fy) = (x as f32, y as f32);
    renderer::viewport().map_or(Vec2::new(fx, fy), |v| v.unmap_point(fx, fy))
}

/// A component reached by a hit test, with the component above it in the
/// walk (Batocera's `getParent()`).
struct Node {
    component: ComponentRef,
    parent: Option<usize>,
}

/// The result of a hit test (`std::vector<GuiComponent*>`): the
/// components under the point, in walk order, with the path to each.
#[derive(Default)]
pub struct HitTest {
    nodes: Vec<Node>,
    hits: Vec<usize>,
    current: Option<usize>,
    /// A component's mouse-over state changed (the frame is redrawn).
    changed: bool,
}

impl HitTest {
    /// An empty result.
    pub fn new() -> Self {
        Self::default()
    }

    fn clear(&mut self) {
        self.nodes.clear();
        self.hits.clear();
        self.current = None;
        self.changed = false;
    }

    /// `pResult->push_back(this)`: the component being tested is under
    /// the point.
    pub fn push_self(&mut self) {
        if let Some(i) = self.current {
            self.hits.push(i);
        }
    }

    /// Notes that a component's look depends on the new point (its
    /// mouse-over state or hot row changed): the frame is redrawn.
    pub fn set_changed(&mut self) {
        self.changed = true;
    }

    /// The components under the point, in walk order.
    pub fn components(&self) -> impl DoubleEndedIterator<Item = &ComponentRef> {
        self.hits.iter().map(|&i| &self.nodes[i].component)
    }

    /// The component of node `i` and every component above it.
    fn chain(&self, mut i: usize) -> Vec<Weak<RefCell<dyn GuiComponent>>> {
        let mut chain = Vec::new();
        loop {
            let node = &self.nodes[i];
            chain.push(Rc::downgrade(&node.component));
            match node.parent {
                Some(p) => i = p,
                None => return chain,
            }
        }
    }
}

/// `child->hitTest(x, y, trans, pResult)` on a shared component: tests it
/// with `hits` knowing it (so that it can add itself) and its parent.
/// A component already borrowed (the one handling the current event) is
/// skipped.
pub fn hit_test_child(
    c: &ComponentRef,
    x: i32,
    y: i32,
    parent_trans: &Transform,
    hits: &mut HitTest,
) -> bool {
    let Ok(mut component) = c.try_borrow_mut() else {
        return false;
    };
    let index = hits.nodes.len();
    hits.nodes.push(Node {
        component: c.clone(),
        parent: hits.current,
    });
    let saved = hits.current.replace(index);
    let hit = component.hit_test(x, y, parent_trans, hits);
    hits.current = saved;
    hit
}

/// Sets `mIsMouseOver`, calling `onMouseEnter` / `onMouseLeave` when it
/// changes.
pub fn set_mouse_over<C: GuiComponent + ?Sized>(c: &mut C, over: bool, hits: &mut HitTest) {
    if c.base().mouse_over == over {
        return;
    }
    c.base_mut().mouse_over = over;
    hits.set_changed();
    if over {
        c.on_mouse_enter();
    } else {
        c.on_mouse_leave();
    }
}

/// `GuiComponent::hitTest`.
///
/// Batocera bug fixed: Batocera composed the component's transform with
/// its parent's in the reverse order of rendering (`getTransform() *
/// parentTransform`), so a scaled component inside a moved parent was
/// tested away from where it is drawn; the test uses the rendering's
/// transform.
pub fn default_hit_test<C: GuiComponent + ?Sized>(
    c: &mut C,
    x: i32,
    y: i32,
    parent_trans: &Transform,
    hits: &mut HitTest,
) -> bool {
    if !c.is_visible() {
        set_mouse_over(c, false, hits);
        return false;
    }
    let trans = *parent_trans * c.get_transform();
    let mut hit = false;
    if x != -1 && y != -1 && screen_rect(&trans, c.get_size()).contains(x, y) {
        hits.push_self();
        set_mouse_over(c, true, hits);
        c.on_mouse_move(x, y);
        hit = true;
    } else {
        set_mouse_over(c, false, hits);
    }
    for child in &c.base().children {
        hit |= hit_test_child(child, x, y, &trans, hits);
    }
    hit
}

// ---------------------------------------------------------------------------
// The window's mouse state
// ---------------------------------------------------------------------------

/// `mMouseCapture`: the component every pointer event goes to, with the
/// components above it when it took it (for its `onclick` action).
struct Capture {
    id: ComponentId,
    chain: Vec<Weak<RefCell<dyn GuiComponent>>>,
    /// The GUI it is in (the root of `chain`), once known.
    root: Option<ComponentId>,
}

/// `mLastShowCursor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CursorState {
    /// Never shown (-2): the first motion at (0, 0), which SDL reports at
    /// start, does not show it.
    Never,
    /// Hidden after a while (-1).
    Hidden,
    /// Shown for so many milliseconds.
    Shown(i32),
}

struct State {
    capture: Option<Capture>,
    /// `mLastMousePoint`.
    last_point: (i32, i32),
    cursor: CursorState,
    /// The platform draws the pointer (`None`: not asked yet).
    platform_cursor: Option<bool>,
    /// The last motion not dispatched yet (coalesced).
    pending_motion: Option<(i32, i32, bool)>,
    /// The hit test reused by every dispatch.
    scratch: Option<HitTest>,
    /// `:/cursor.png`, loaded the first time it is drawn.
    cursor_texture: Option<Rc<TextureResource>>,
    /// A pointer event was seen.
    used: bool,
    /// The window's geometry.
    geometry: Option<Geometry>,
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            capture: None,
            last_point: (0, 0),
            cursor: CursorState::Never,
            platform_cursor: None,
            pending_motion: None,
            scratch: None,
            cursor_texture: None,
            used: false,
            geometry: None,
        })
    };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

thread_local! {
    /// Batocera's `Settings::DebugMouse` (I15, Ctrl-M with `--debug`): a
    /// runtime flag, never saved.
    static DEBUG_MOUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the mouse debug view is on: the texts, menu rows and help
/// prompts under the pointer are marked.
pub fn debug_mouse() -> bool {
    DEBUG_MOUSE.with(std::cell::Cell::get)
}

/// Turns the mouse debug view on or off.
pub fn set_debug_mouse(on: bool) {
    DEBUG_MOUSE.with(|d| d.set(on));
    frame_elision::request();
}

thread_local! {
    /// A light gun's shot is being dispatched while a GUI is stacked over
    /// the views (see [`gun_menu_shot`]).
    static GUN_MENU_SHOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the button event being dispatched is a light gun's trigger and a
/// GUI is stacked over the views (a menu, an option list, a message box).
///
/// Owner's decision (2026-11-27), a documented deviation from Batocera:
/// in a menu a gun's shot that hits no element confirms the selected row,
/// as the accept button does. Batocera's gun clicks where it aims like a
/// mouse: a menu's background, title and empty list space take the click
/// without confirming, and a click outside the frame closes the menu. A
/// real mouse, the views and the off-screen trigger (button 3) keep
/// Batocera's behavior.
pub fn gun_menu_shot() -> bool {
    GUN_MENU_SHOT.with(std::cell::Cell::get)
}

/// Runs `f` (a button event) as a light gun's shot: [`gun_menu_shot`] holds
/// while it runs when a GUI is stacked over the views, as
/// `getGuiStackSize() > 1` (`VideoComponent`'s own test).
pub fn as_gun_shot<R>(f: impl FnOnce() -> R) -> R {
    GUN_MENU_SHOT.with(|g| g.set(window::get_gui_stack_size() > 1));
    let result = f();
    GUN_MENU_SHOT.with(|g| g.set(false));
    result
}

/// What a menu GUI's `onMouseClick` returns for a button that reached the
/// GUI itself (no element under the pointer took it): `close` runs for a
/// press of button 1 outside the menu's frame (`menu_over` false), as
/// Batocera's does. The button is taken (button 1) so that the OK the
/// mouse's configuration sends is not.
///
/// Gun shots confirm instead (see [`gun_menu_shot`]): the button is not
/// taken, the OK follows and confirms the selected row, inside the frame
/// or outside it.
pub fn menu_background_click(
    button: i32,
    pressed: bool,
    menu_over: bool,
    close: impl FnOnce(),
) -> Option<bool> {
    if button == 1 && gun_menu_shot() {
        return Some(false);
    }
    if pressed && button == 1 && !menu_over {
        close();
        return Some(true);
    }
    Some(button == 1)
}

/// How long the pointer stays shown after the last move.
pub const CURSOR_HIDE_MS: i32 = 5000;

/// `Window::setMouseCapture(this)`: every pointer event goes to `id` until
/// released.
pub fn set_mouse_capture(id: ComponentId) {
    with(|s| {
        s.capture = Some(Capture {
            id,
            chain: Vec::new(),
            root: None,
        });
    });
}

/// `Window::releaseMouseCapture`.
pub fn release_mouse_capture() {
    with(|s| s.capture = None);
}

/// `Window::hasMouseCapture(this)`.
pub fn has_mouse_capture(id: ComponentId) -> bool {
    with(|s| s.capture.as_ref().is_some_and(|c| c.id == id))
}

/// `Window::removeGui`'s `if (mMouseCapture == gui) mMouseCapture =
/// nullptr`.
///
/// Batocera bug fixed (review W2-10): a capture held by a component of
/// the removed GUI (a list in a menu) was kept on a deleted component;
/// it ends with its GUI.
pub fn on_gui_removed(id: ComponentId) {
    with(|s| {
        if s.capture
            .as_ref()
            .is_some_and(|c| c.id == id || c.root == Some(id))
        {
            s.capture = None;
        }
    });
}

/// `mLastMousePoint`, in screen pixels.
pub fn last_mouse_point() -> (i32, i32) {
    with(|s| s.last_point)
}

/// The window's geometry, for [`physical_screen_to_rotated_screen`]
/// (`Renderer::createWindow`'s result).
pub fn set_geometry(geometry: Geometry) {
    with(|s| s.geometry = Some(geometry));
}

/// The window's size in pixels (the screen's before a window exists): what
/// a light gun's position is scaled to, as SDL reports a gun's clicks.
pub fn window_size() -> (i32, i32) {
    match with(|s| s.geometry) {
        Some(g) => (g.window_width, g.window_height),
        None => (renderer::get_screen_width(), renderer::get_screen_height()),
    }
}

/// `Renderer::physicalScreenToRotatedScreen`: the screen pixel shown at
/// window pixel `(x, y)`.
///
/// Batocera bug fixed: Batocera took the window position as the screen
/// position (`ScreenOffsetX` / `ScreenOffsetY` ignored, so the pointer hit
/// what was drawn that far away) and its rotated positions were a pixel
/// off; the renderer's own window-to-screen mapping is used.
pub fn physical_screen_to_rotated_screen(x: i32, y: i32) -> (i32, i32) {
    match with(|s| s.geometry) {
        Some(g) => g.window_to_screen(x, y),
        None => (x, y),
    }
}

/// The scratch hit test, filled by `Window::hitTest(x, y)`: the top GUI,
/// then the help bar.
fn window_hit_test(x: i32, y: i32) -> HitTest {
    let mut hits = with(|s| s.scratch.take()).unwrap_or_default();
    hits.clear();
    if let Some(gui) = window::peek_gui() {
        hit_test_child(&gui, x, y, &Transform::IDENTITY, &mut hits);
        if let Some(help) = window::help_component() {
            let help: ComponentRef = help;
            let visible = help.try_borrow().is_ok_and(|h| h.is_visible());
            if visible {
                hit_test_child(&help, x, y, &Transform::IDENTITY, &mut hits);
            }
        }
    }
    if hits.changed {
        frame_elision::request();
    }
    hits
}

/// Gives the scratch hit test back (its components are released).
fn recycle(mut hits: HitTest) {
    hits.clear();
    with(|s| s.scratch = Some(hits));
}

/// `Window::pushGui`'s `hitTest(-1, -1)` on the GUI being covered: every
/// component under the pointer is told it left. Nothing until a pointer
/// was used.
pub fn clear_hover_of(gui: &ComponentRef) {
    if !with(|s| s.used) {
        return;
    }
    let free = gui_is_free(gui);
    let gui = gui.clone();
    let clear = move || {
        let mut hits = HitTest::new();
        hit_test_child(&gui, -1, -1, &Transform::IDENTITY, &mut hits);
        if hits.changed {
            frame_elision::request();
        }
    };
    if free {
        clear();
    } else {
        // (the GUI is handling the event that covers it)
        window::defer(clear);
    }
}

fn gui_is_free(gui: &ComponentRef) -> bool {
    gui.try_borrow_mut().is_ok()
}

/// The components from one up to the root of a hit path.
type Chain = Vec<Weak<RefCell<dyn GuiComponent>>>;

/// The captured component, if it still exists.
fn capture_target() -> Option<(ComponentRef, Chain)> {
    with(|s| {
        let capture = s.capture.as_ref()?;
        let target = capture.chain.first()?.upgrade()?;
        Some((target, capture.chain.clone()))
    })
}

/// After `c` handled a press: if it took the mouse capture, the capture
/// remembers it and the components above it.
fn adopt_capture(id: ComponentId, chain: &dyn Fn() -> Vec<Weak<RefCell<dyn GuiComponent>>>) {
    let needs = with(|s| {
        s.capture
            .as_ref()
            .is_some_and(|c| c.id == id && c.chain.is_empty())
    });
    if needs {
        let chain = chain();
        let root = chain
            .last()
            .and_then(Weak::upgrade)
            .and_then(|c| c.try_borrow().ok().map(|c| c.id()));
        with(|s| {
            if let Some(c) = s.capture.as_mut() {
                c.chain = chain;
                c.root = root;
            }
        });
    }
}

/// The theme's `onclick` action of a component (`mClickAction`), empty
/// for none.
fn click_action(c: &dyn GuiComponent) -> String {
    theme_ext::as_themed_ref(c)
        .and_then(|t| t.theme_ext())
        .map(|e| e.click_action.clone())
        .unwrap_or_default()
}

/// `onAction(action)` on the first component of `chain`, then on each
/// component above it until one handles it (Batocera's `getParent()`).
pub fn run_action(chain: &[Weak<RefCell<dyn GuiComponent>>], action: &str) -> bool {
    for c in chain {
        let Some(c) = c.upgrade() else {
            continue;
        };
        let Ok(mut c) = c.try_borrow_mut() else {
            continue;
        };
        if c.on_action(action) {
            return true;
        }
    }
    false
}

/// `onMouseClick` of a component: its own handler, or `GuiComponent`'s
/// (the `onclick` action). `chain` gives the component and those above it.
fn mouse_click(
    c: &ComponentRef,
    chain: &dyn Fn() -> Vec<Weak<RefCell<dyn GuiComponent>>>,
    button: i32,
    pressed: bool,
    x: i32,
    y: i32,
) -> bool {
    let (handled, id) = {
        let Ok(mut component) = c.try_borrow_mut() else {
            return false;
        };
        (
            component.on_mouse_click(button, pressed, x, y),
            component.id(),
        )
    };
    adopt_capture(id, chain);
    if let Some(handled) = handled {
        return handled;
    }

    // GuiComponent::onMouseClick
    let action = match c.try_borrow() {
        Ok(component) if button == 1 => click_action(&*component),
        _ => return false,
    };
    if action.is_empty() {
        return false;
    }
    let mut component = c.borrow_mut();
    if pressed {
        component.base_mut().mouse_pressed = true;
        drop(component);
        set_mouse_capture(id);
        adopt_capture(id, chain);
    } else if component.base().mouse_pressed {
        release_mouse_capture();
        component.base_mut().mouse_pressed = false;
        let over = component.base().mouse_over;
        drop(component);
        if over {
            run_action(&chain(), &action);
        }
    }
    true
}

/// `Window::processMouseMove`.
pub fn process_mouse_move(x: i32, y: i32, touch_screen: bool) {
    with(|s| s.used = true);
    if !touch_screen {
        let shown = with(|s| {
            let show = s.cursor != CursorState::Never || x != 0 || y != 0;
            if show {
                s.cursor = CursorState::Shown(0);
            }
            show
        });
        if shown {
            show_cursor(true);
            power_saver::wake_in(CURSOR_HIDE_MS + 1);
        }
    }

    let point = physical_screen_to_rotated_screen(x, y);
    with(|s| s.last_point = point);
    if with(|s| s.platform_cursor) == Some(false) {
        // the pointer drawn by the window moved
        frame_elision::request();
    }

    if window::peek_gui().is_none() {
        return;
    }
    let hits = window_hit_test(point.0, point.1);
    if let Some((target, _)) = capture_target() {
        if let Ok(mut t) = target.try_borrow_mut() {
            t.on_mouse_move(point.0, point.1);
        }
    } else {
        for c in hits.components().rev() {
            if let Ok(mut c) = c.try_borrow_mut() {
                c.on_mouse_move(point.0, point.1);
            }
        }
    }
    recycle(hits);
    window::flush_deferred();
}

/// `Window::processMouseButton`: true if a component took the button.
pub fn process_mouse_button(button: i32, down: bool, x: i32, y: i32) -> bool {
    flush_motion();
    with(|s| s.used = true);
    frame_elision::request();
    let point = physical_screen_to_rotated_screen(x, y);
    with(|s| s.last_point = point);

    let handled = if let Some((target, chain)) = capture_target() {
        mouse_click(&target, &|| chain.clone(), button, down, point.0, point.1);
        true
    } else if with(|s| s.capture.is_some()) {
        // the captured component is gone (Batocera kept a dangling
        // pointer): the capture ends
        release_mouse_capture();
        false
    } else {
        let hits = window_hit_test(point.0, point.1);
        let mut handled = false;
        for k in (0..hits.hits.len()).rev() {
            let i = hits.hits[k];
            let c = hits.nodes[i].component.clone();
            if mouse_click(&c, &|| hits.chain(i), button, down, point.0, point.1) {
                handled = true;
                break;
            }
        }
        recycle(hits);
        handled
    };
    window::flush_deferred();
    handled
}

/// `Window::processMouseWheel`.
pub fn process_mouse_wheel(delta: i32) {
    flush_motion();
    with(|s| s.used = true);
    frame_elision::request();
    if window::peek_gui().is_none() {
        return;
    }
    let (x, y) = last_mouse_point();
    let hits = window_hit_test(x, y);
    if let Some((target, _)) = capture_target() {
        if let Ok(mut t) = target.try_borrow_mut() {
            t.on_mouse_wheel(delta);
        }
        recycle(hits);
    } else {
        for c in hits.components().rev() {
            if c.try_borrow_mut()
                .is_ok_and(|mut c| c.on_mouse_wheel(delta))
            {
                break;
            }
        }
        recycle(hits);
        recycle(window_hit_test(x, y));
    }
    window::flush_deferred();
}

/// Records a pointer motion; it is dispatched at the next frame or before
/// the next button or wheel event (a burst of moves is one hit test).
pub fn queue_motion(x: i32, y: i32, touch_screen: bool) {
    with(|s| s.pending_motion = Some((x, y, touch_screen)));
    frame_elision::request();
}

/// Tests: the motion [`queue_motion`] recorded, taken.
#[cfg(test)]
pub(crate) fn take_queued_motion() -> Option<(i32, i32, bool)> {
    with(|s| s.pending_motion.take())
}

/// Dispatches the motion [`queue_motion`] recorded.
pub fn flush_motion() {
    if let Some((x, y, touch)) = with(|s| s.pending_motion.take()) {
        process_mouse_move(x, y, touch);
    }
}

/// `SDL_ShowCursor`; the window draws the pointer where the platform has
/// none.
fn show_cursor(show: bool) {
    let platform = super::input_manager::show_cursor(show);
    with(|s| s.platform_cursor = Some(platform));
    if !platform {
        frame_elision::request();
    }
}

/// `Window::update`'s part: the pending motion, and the pointer hidden 5 s
/// after the last move.
pub fn update(delta_time: i32) {
    flush_motion();
    let hide = with(|s| match s.cursor {
        CursorState::Shown(ms) => {
            let ms = ms.saturating_add(delta_time);
            if ms > CURSOR_HIDE_MS {
                s.cursor = CursorState::Hidden;
                true
            } else {
                s.cursor = CursorState::Shown(ms);
                // (the main loop's earliest wake may have been an
                // earlier move's: the next one is asked again)
                power_saver::wake_in(CURSOR_HIDE_MS + 1 - ms);
                false
            }
        }
        _ => false,
    });
    if hide {
        show_cursor(false);
    }
}

/// Whether the pointer shows.
pub fn is_cursor_shown() -> bool {
    with(|s| matches!(s.cursor, CursorState::Shown(_)))
}

/// Draws the pointer where the platform has none: Batocera's
/// `cursor.png` (the arrow its Windows build draws for a mouse), its tip at
/// the pointer, a 38th of the screen's height (width on a vertical
/// screen) high. Nothing while it is hidden.
pub fn render_cursor() {
    let (shown, platform) =
        with(|s| (matches!(s.cursor, CursorState::Shown(_)), s.platform_cursor));
    if !shown || platform != Some(false) {
        return;
    }
    let texture = with(|s| {
        s.cursor_texture
            .get_or_insert_with(|| TextureResource::get(":/cursor.png", false, true, true, false))
            .clone()
    });
    if !texture.bind() {
        return;
    }
    let (w, h) = (renderer::get_screen_width(), renderer::get_screen_height());
    let pointer_size = (if h > w { w } else { h }) / 38;
    let size = texture.get_size();
    let (sw, sh) =
        super::image_io::adjust_picture_size((size.x, size.y), (pointer_size, pointer_size), false);
    let (x, y) = last_mouse_point();
    let (x, y) = (x as f32, y as f32);
    let (r, b) = (x + sw as f32, y + sh as f32);
    let color = 0xFFFF_FFFF;
    // (the pointer is in the screen's pixels, outside a Sinden border's
    // screen margin, as the crosshairs)
    let margin = renderer::set_screen_margin(0, 0);
    renderer::set_matrix(&Transform::IDENTITY);
    let vertices = [
        Vertex::new(Vec2::new(x, y), Vec2::new(0.0, 0.0), color),
        Vertex::new(Vec2::new(x, b), Vec2::new(0.0, 1.0), color),
        Vertex::new(Vec2::new(r, y), Vec2::new(1.0, 0.0), color),
        Vertex::new(Vec2::new(r, b), Vec2::new(1.0, 1.0), color),
    ];
    renderer::draw_triangle_strips(&vertices);
    renderer::set_screen_margin(margin.0, margin.1);
}

#[cfg(test)]
pub(crate) fn reset_for_test() {
    with(|s| {
        s.capture = None;
        s.last_point = (0, 0);
        s.cursor = CursorState::Never;
        s.platform_cursor = None;
        s.pending_motion = None;
        s.scratch = None;
        s.used = false;
    });
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod test_util;
