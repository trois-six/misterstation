//! Characterization of Batocera's mouse dispatch: hit testing, the
//! `onclick` action handed up the hit path, the mouse capture, the wheel,
//! the buttons nobody takes, the pointer hidden after 5 s.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::core::backend::{Event, EventSource, JoystickId, JoystickInfo};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::theme_ext::{ThemeExt, Themed};
use crate::core::gui_component::{self, GuiComponentBase};
use crate::core::input_config::{Input, InputConfig};
use crate::core::input_manager;
use crate::core::math::Vec3;
use crate::test_support::TempHome;

type Log = Rc<RefCell<Vec<String>>>;

/// A component logging what the mouse does to it.
struct Probe {
    base: GuiComponentBase,
    name: &'static str,
    log: Log,
    /// Its `onAction` takes these actions.
    actions: &'static [&'static str],
    /// Its `onMouseClick` (`None`: GuiComponent's).
    click: Option<bool>,
    /// It captures the mouse on a press.
    captures: bool,
    /// Its `onMouseWheel` result.
    wheel: bool,
}

impl Probe {
    fn new(name: &'static str, log: &Log, pos: (f32, f32), size: (f32, f32)) -> Self {
        let mut p = Self {
            base: GuiComponentBase::new(),
            name,
            log: log.clone(),
            actions: &[],
            click: None,
            captures: false,
            wheel: false,
        };
        p.set_position(pos.0, pos.1, 0.0);
        p.set_size(size.0, size.1);
        p
    }

    fn note(&self, what: String) {
        self.log.borrow_mut().push(format!("{} {what}", self.name));
    }
}

impl GuiComponent for Probe {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.note(format!(
            "input {}={}",
            input.value,
            config.get_mapped_to(input).join(",")
        ));
        true
    }
    fn on_mouse_enter(&mut self) {
        self.note("enter".into());
    }
    fn on_mouse_leave(&mut self) {
        self.note("leave".into());
    }
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.note(format!("wheel {delta}"));
        self.wheel
    }
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let handled = self.click?;
        self.note(format!("click {button} {pressed}"));
        if self.captures {
            if pressed {
                set_mouse_capture(self.id());
            } else {
                release_mouse_capture();
            }
        }
        Some(handled)
    }
    fn on_action(&mut self, action: &str) -> bool {
        self.note(format!("action {action}"));
        self.actions.contains(&action)
    }
}

fn probe(p: Probe) -> Rc<RefCell<Probe>> {
    gui_component::make(p)
}

/// An image with a theme `onclick` action.
fn clickable_image(action: &str, pos: (f32, f32), size: (f32, f32)) -> ComponentRef {
    crate::core::components::register_theme_extras();
    let mut image = ImageComponent::new();
    *image.theme_ext_slot() = Some(Box::new(ThemeExt {
        click_action: action.to_owned(),
        ..ThemeExt::new("image")
    }));
    image.set_position(pos.0, pos.1, 0.0);
    image.set_size(size.0, size.1);
    gui_component::as_ref(&gui_component::make(image))
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

fn press(x: i32, y: i32) -> bool {
    process_mouse_button(1, true, x, y)
}

fn release(x: i32, y: i32) -> bool {
    process_mouse_button(1, false, x, y)
}

#[test]
fn ctrl_m_toggles_the_mouse_debug_view_in_debug_mode() {
    use crate::core::backend::keycodes::SDLK_m;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    let _home = TempHome::new();
    reset_for_test();
    input_manager::init(Box::new(CtrlHeld));
    let keyboard = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
    let ctrl_m = Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_m, 1, false);
    // without --debug: nothing
    crate::core::settings::set_bool("Debug", false);
    window::input(&keyboard, ctrl_m);
    assert!(!debug_mouse());
    crate::core::settings::set_bool("Debug", true);
    window::input(&keyboard, ctrl_m);
    assert!(debug_mouse());
    window::input(&keyboard, ctrl_m);
    assert!(!debug_mouse());
    crate::core::settings::set_bool("Debug", false);
    drop(input_manager::deinit());
}

/// A keyboard with left Ctrl held.
struct CtrlHeld;

impl EventSource for CtrlHeld {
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
        crate::core::backend::keymod::LCTRL
    }
    fn set_text_input(&mut self, _enabled: bool) {}
}

#[test]
fn screen_rects_hold_their_edges() {
    let mut t = Transform::IDENTITY;
    t.translate(Vec3::new(10.4, 20.6, 0.0));
    t.scale(2.0);
    let r = screen_rect(&t, Vec2::new(5.0, 5.0));
    assert_eq!(
        r,
        ScreenRect {
            x: 10,
            y: 21,
            w: 10,
            h: 10
        }
    );
    assert!(r.contains(10, 21) && r.contains(20, 31));
    assert!(!r.contains(9, 21) && !r.contains(21, 31));
}

#[test]
fn the_hit_test_walks_parents_before_children_and_tracks_hovering() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let root = probe(Probe::new("root", &log, (0.0, 0.0), (100.0, 100.0)));
    let child = probe(Probe::new("child", &log, (50.0, 50.0), (20.0, 20.0)));
    // drawn with the parent's transform: the parent moved, the child too
    root.borrow_mut().set_position(10.0, 0.0, 0.0);
    root.borrow_mut()
        .base_mut()
        .add_child(gui_component::as_ref(&child));
    let root_ref = gui_component::as_ref(&root);

    let mut hits = HitTest::new();
    assert!(hit_test_child(
        &root_ref,
        65,
        55,
        &Transform::IDENTITY,
        &mut hits
    ));
    let names: Vec<ComponentId> = hits.components().map(|c| c.borrow().id()).collect();
    assert_eq!(names, [root.borrow().id(), child.borrow().id()]);
    assert_eq!(take(&log), ["root enter", "child enter"]);
    assert!(child.borrow().base().mouse_over);

    // out of the child (which is at 60..80 on screen), still in the root
    let mut hits = HitTest::new();
    hit_test_child(&root_ref, 59, 55, &Transform::IDENTITY, &mut hits);
    assert_eq!(hits.components().count(), 1);
    assert_eq!(take(&log), ["child leave"]);

    // no point: everything is left
    let mut hits = HitTest::new();
    assert!(!hit_test_child(
        &root_ref,
        -1,
        -1,
        &Transform::IDENTITY,
        &mut hits
    ));
    assert_eq!(take(&log), ["root leave"]);
    assert!(hits.changed);

    // an invisible component is never hit, nor its children
    root.borrow_mut().set_visible(false);
    let mut hits = HitTest::new();
    assert!(!hit_test_child(
        &root_ref,
        65,
        55,
        &Transform::IDENTITY,
        &mut hits
    ));
    assert_eq!(hits.components().count(), 0);
}

#[test]
fn an_onclick_action_runs_on_release_over_it_and_goes_up_to_the_view() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let mut view = Probe::new("view", &log, (0.0, 0.0), (640.0, 480.0));
    view.actions = &["video"];
    let view = probe(view);
    let image = clickable_image("video", (100.0, 100.0), (50.0, 50.0));
    view.borrow_mut().base_mut().add_child(image.clone());
    window::push_gui(gui_component::as_ref(&view));
    take(&log);

    // pressed and released over it: the view runs it
    assert!(press(120, 120));
    assert!(has_mouse_capture(image.borrow().id()));
    assert!(take(&log).iter().all(|l| !l.contains("action")));
    assert!(release(121, 121));
    assert!(!has_mouse_capture(image.borrow().id()));
    assert_eq!(take(&log), ["view action video"]);

    // released elsewhere: nothing (the capture still takes the release)
    assert!(press(120, 120));
    process_mouse_move(300, 300, true);
    assert!(release(300, 300));
    assert!(!take(&log).iter().any(|l| l.contains("action")));

    // `none` is taken by the element itself
    let quiet = clickable_image("none", (200.0, 200.0), (10.0, 10.0));
    view.borrow_mut().base_mut().add_child(quiet);
    assert!(press(205, 205));
    assert!(release(205, 205));
    assert!(!take(&log).iter().any(|l| l.contains("action")));

    // another button: not taken by the element
    assert!(!process_mouse_button(3, true, 120, 120));
}

#[test]
fn an_action_nobody_knows_ends_unhandled() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let view = probe(Probe::new("view", &log, (0.0, 0.0), (640.0, 480.0)));
    view.borrow_mut()
        .base_mut()
        .add_child(clickable_image("teleport", (0.0, 0.0), (10.0, 10.0)));
    window::push_gui(gui_component::as_ref(&view));
    assert!(press(5, 5));
    assert!(release(5, 5));
    assert_eq!(
        take(&log)
            .into_iter()
            .filter(|l| l.contains("action"))
            .collect::<Vec<_>>(),
        ["view action teleport"]
    );
}

#[test]
fn the_deepest_component_takes_the_click_first_and_the_capture_keeps_it() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let mut root = Probe::new("root", &log, (0.0, 0.0), (640.0, 480.0));
    root.click = Some(true);
    let root = probe(root);
    let mut list = Probe::new("list", &log, (0.0, 0.0), (100.0, 100.0));
    list.click = Some(true);
    list.captures = true;
    let list = probe(list);
    root.borrow_mut()
        .base_mut()
        .add_child(gui_component::as_ref(&list));
    window::push_gui(gui_component::as_ref(&root));
    take(&log);

    assert!(press(10, 10));
    assert_eq!(
        take(&log),
        ["root enter", "list enter", "list click 1 true"]
    );
    // while captured, the release goes to it wherever the pointer is
    assert!(release(500, 400));
    assert_eq!(take(&log), ["list click 1 false"]);
    // outside the list: the root
    assert!(press(500, 400));
    assert_eq!(take(&log), ["list leave", "root click 1 true"]);
}

#[test]
fn the_wheel_goes_to_the_deepest_component_using_it() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let mut root = Probe::new("root", &log, (0.0, 0.0), (640.0, 480.0));
    root.wheel = true;
    let root = probe(root);
    let grid = probe(Probe::new("grid", &log, (0.0, 0.0), (100.0, 100.0)));
    root.borrow_mut()
        .base_mut()
        .add_child(gui_component::as_ref(&grid));
    window::push_gui(gui_component::as_ref(&root));
    process_mouse_move(10, 10, false);
    take(&log);
    process_mouse_wheel(-1);
    assert_eq!(take(&log), ["grid wheel -1", "root wheel -1"]);
    grid.borrow_mut().wheel = true;
    process_mouse_wheel(1);
    assert_eq!(take(&log), ["grid wheel 1"]);
}

use super::test_util::NoDevices;

#[test]
fn a_button_nobody_takes_is_an_input_of_the_mouse_configuration() {
    let _home = TempHome::new();
    reset_for_test();
    input_manager::init(Box::new(NoDevices));
    let log = Log::default();
    window::push_gui(gui_component::as_ref(&probe(Probe::new(
        "gui",
        &log,
        (0.0, 0.0),
        (640.0, 480.0),
    ))));
    take(&log);
    input_manager::parse_event(&Event::MouseButton {
        button: 1,
        down: true,
        x: 5,
        y: 5,
    });
    input_manager::parse_event(&Event::MouseButton {
        button: 3,
        down: false,
        x: 5,
        y: 5,
    });
    assert_eq!(take(&log), ["gui enter", "gui input 1=a", "gui input 0=b"]);

    // a list row clicked twice: `sendMouseClick`
    input_manager::send_mouse_click(1);
    assert_eq!(take(&log), ["gui input 1=a", "gui input 0=a"]);
    drop(input_manager::deinit());
}

#[test]
fn motions_are_coalesced_and_mice_are_ignored_on_batocera() {
    let _home = TempHome::new();
    reset_for_test();
    let log = Log::default();
    let gui = probe(Probe::new("gui", &log, (100.0, 100.0), (10.0, 10.0)));
    window::push_gui(gui_component::as_ref(&gui));
    take(&log);
    for x in [0, 50, 105] {
        input_manager::parse_event(&Event::MouseMotion {
            x,
            y: 105,
            touch: false,
        });
    }
    assert!(take(&log).is_empty());
    update(0);
    // one hit test, at the last position
    assert_eq!(take(&log), ["gui enter"]);
    assert_eq!(last_mouse_point(), (105, 105));

    // on a Batocera installation only the touch screens move
    crate::core::installation::set_batocera_for_test(true);
    input_manager::parse_event(&Event::MouseMotion {
        x: 0,
        y: 0,
        touch: false,
    });
    update(0);
    assert_eq!(last_mouse_point(), (105, 105));
    input_manager::parse_event(&Event::MouseMotion {
        x: 1,
        y: 2,
        touch: true,
    });
    update(0);
    assert_eq!(last_mouse_point(), (1, 2));
    crate::core::installation::set_batocera_for_test(false);
}

#[test]
fn the_pointer_shows_while_moving_and_hides_after_5_s() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    // SDL's first motion at (0, 0) shows nothing
    process_mouse_move(0, 0, false);
    assert!(!is_cursor_shown());
    process_mouse_move(3, 4, false);
    assert!(is_cursor_shown());
    update(5000);
    assert!(is_cursor_shown());
    update(1);
    assert!(!is_cursor_shown());
    // a touch never shows it
    process_mouse_move(30, 40, true);
    assert!(!is_cursor_shown());
    process_mouse_move(0, 0, false);
    assert!(is_cursor_shown());
}

#[test]
fn a_covered_gui_is_left_and_a_removed_one_loses_the_capture() {
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let mut bottom = Probe::new("bottom", &log, (0.0, 0.0), (640.0, 480.0));
    bottom.click = Some(true);
    bottom.captures = true;
    let bottom = probe(bottom);
    window::push_gui(gui_component::as_ref(&bottom));
    assert!(press(5, 5));
    assert_eq!(take(&log), ["bottom enter", "bottom click 1 true"]);
    let top = probe(Probe::new("top", &log, (0.0, 0.0), (640.0, 480.0)));
    window::push_gui(gui_component::as_ref(&top));
    assert_eq!(take(&log), ["bottom leave"]);
    let id = bottom.borrow().id();
    assert!(has_mouse_capture(id));
    window::remove_gui(id);
    assert!(!has_mouse_capture(id));
}

#[test]
fn clicks_under_the_screensaver_only_wake_it() {
    let _home = TempHome::new();
    reset_for_test();
    let log = Log::default();
    let mut gui = Probe::new("gui", &log, (0.0, 0.0), (640.0, 480.0));
    gui.click = Some(true);
    window::push_gui(gui_component::as_ref(&probe(gui)));
    take(&log);
    input_manager::init(Box::new(NoDevices));
    crate::core::window::with(|w| w.sleeping = true);
    input_manager::parse_mouse_button(1, true, 5, 5);
    assert!(take(&log).iter().all(|l| !l.contains("click")));
    assert!(!window::is_sleeping());
    drop(input_manager::deinit());
}

#[test]
fn the_pointer_asks_again_for_its_hide_wake() {
    // review W2-10: the main loop keeps the earliest wake, an earlier
    // move's; each update while the pointer shows asks for the next one
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    process_mouse_move(3, 4, false);
    power_saver::clear_wake_for_test();
    update(1000);
    let left = power_saver::wake_in_ms_for_test().expect("a wake is asked");
    assert!((3900..=4001).contains(&left), "{left}");
    power_saver::clear_wake_for_test();
}

#[test]
fn the_wheel_under_the_screensaver_only_wakes() {
    let _home = TempHome::new();
    reset_for_test();
    let log = Log::default();
    let mut gui = Probe::new("gui", &log, (0.0, 0.0), (640.0, 480.0));
    gui.wheel = true;
    window::push_gui(gui_component::as_ref(&probe(gui)));
    process_mouse_move(5, 5, false);
    take(&log);
    crate::core::window::with(|w| w.sleeping = true);
    input_manager::parse_event(&Event::MouseWheel { y: -1 });
    assert!(!window::is_sleeping());
    assert!(take(&log).is_empty(), "no scroll of the hidden GUI");
    input_manager::parse_event(&Event::MouseWheel { y: -1 });
    assert_eq!(take(&log), ["gui wheel -1"]);
}

#[test]
fn a_capture_ends_with_the_gui_of_its_component() {
    // review W2-10: a list of a menu held the capture after the menu went
    let _lock = crate::core::test_lock::lock();
    reset_for_test();
    let log = Log::default();
    let gui = probe(Probe::new("menu", &log, (0.0, 0.0), (640.0, 480.0)));
    let mut list = Probe::new("list", &log, (0.0, 0.0), (100.0, 100.0));
    list.click = Some(true);
    list.captures = true;
    let list = probe(list);
    gui.borrow_mut()
        .base_mut()
        .add_child(gui_component::as_ref(&list));
    window::push_gui(gui_component::as_ref(&gui));
    assert!(press(10, 10));
    let list_id = list.borrow().id();
    assert!(has_mouse_capture(list_id));
    window::remove_gui(gui.borrow().id());
    assert!(!has_mouse_capture(list_id));
}

#[test]
fn a_light_gun_moves_the_pointer_past_its_tolerance() {
    use crate::core::gun_manager::{GunData, send_inputs};
    let _home = TempHome::new();
    reset_for_test();
    let old = GunData {
        x: 0.5,
        y: 0.5,
        ..GunData::default()
    };
    // within `GunMoveTolerence` (2.5 % of the screen): nothing
    let near = GunData { x: 0.51, ..old };
    send_inputs(&old, &near);
    update(0);
    assert_eq!(last_mouse_point(), (0, 0));
    // past it: the pointer moves there, hovering, not shown (a touch)
    let far = GunData { x: 0.75, ..old };
    send_inputs(&old, &far);
    update(0);
    let (w, h) = window_size();
    assert_eq!(
        last_mouse_point(),
        ((0.75 * w as f32) as i32, (0.5 * h as f32) as i32)
    );
    assert!(!is_cursor_shown());
}

/// Inside a Sinden border's screen margin (Batocera's `getScreenRect(...,
/// viewPort = true)`), the rectangles the pointer is compared with are
/// where the margin shows them: the pointer, in the screen's pixels, hits
/// what is drawn under it, not what the layout has there.
#[test]
fn inside_a_screen_margin_the_pointer_hits_what_is_drawn_under_it() {
    let _lock = crate::core::test_lock::lock();
    crate::core::components::test_util::screen();
    reset_for_test();
    let log = Log::default();
    let view = probe(Probe::new("view", &log, (0.0, 0.0), (1280.0, 720.0)));
    let row = probe(Probe::new("row", &log, (1000.0, 600.0), (200.0, 50.0)));
    view.borrow_mut()
        .base_mut()
        .add_child(gui_component::as_ref(&row));
    let view_ref = gui_component::as_ref(&view);
    let names = |x: i32, y: i32| {
        let mut hits = HitTest::new();
        hit_test_child(&view_ref, x, y, &Transform::IDENTITY, &mut hits);
        hits.components()
            .map(|c| c.borrow().id())
            .collect::<Vec<_>>()
    };
    let (view_id, row_id) = (view.borrow().id(), row.borrow().id());
    // without a margin, the layout's rectangles
    assert_eq!(names(1190, 640), [view_id, row_id]);
    assert_eq!(names(5, 5), [view_id]);

    for margin in [26, 13, 39] {
        renderer::set_screen_margin(margin, margin);
        let v = renderer::viewport().unwrap();
        let drawn = v.map_rect(renderer::Rect::new(1000, 600, 200, 50));
        assert_eq!(
            screen_rect(
                &Transform::from_translation(Vec3::new(1000.0, 600.0, 0.0)),
                Vec2::new(200.0, 50.0)
            ),
            ScreenRect {
                x: drawn.x,
                y: drawn.y,
                w: drawn.w,
                h: drawn.h
            }
        );
        // the row's drawn corners hit it, the layout's far corner does not
        assert_eq!(names(drawn.x, drawn.y), [view_id, row_id], "{margin}");
        assert_eq!(
            names(drawn.x + drawn.w, drawn.y + drawn.h),
            [view_id, row_id],
            "{margin}"
        );
        assert_eq!(names(1190, 640), [view_id], "{margin}");
        // the border hits nothing
        assert!(names(margin - 1, margin - 1).is_empty(), "{margin}");
        assert!(names(1280 - margin + 1, 360).is_empty(), "{margin}");
        // the layout's place of a physical pointer (a slider's drag)
        let p = layout_point(drawn.x, drawn.y);
        assert!(
            (p.x - 1000.0).abs() < 1.5 && (p.y - 600.0).abs() < 1.5,
            "{p:?}"
        );
    }
    renderer::set_screen_margin(0, 0);
    assert_eq!(layout_point(17, 23), Vec2::new(17.0, 23.0));
}

/// A light gun's shot inside the border clicks the element drawn where it
/// aims (its `onclick` action runs).
#[test]
#[allow(clippy::cast_precision_loss, reason = "screen pixels")]
fn a_gun_shot_inside_the_border_clicks_what_is_drawn_where_it_aims() {
    use crate::core::gun_manager::{GunData, send_inputs};
    let _home = TempHome::new();
    crate::core::components::test_util::screen();
    reset_for_test();
    let log = Log::default();
    let mut view = Probe::new("view", &log, (0.0, 0.0), (1280.0, 720.0));
    view.actions = &["video"];
    let view = probe(view);
    let image = clickable_image("video", (1000.0, 600.0), (200.0, 50.0));
    view.borrow_mut().base_mut().add_child(image);
    window::push_gui(gui_component::as_ref(&view));
    renderer::set_screen_margin(26, 26);
    let v = renderer::viewport().unwrap();
    let drawn = v.map_rect(renderer::Rect::new(1000, 600, 200, 50));
    let (w, h) = window_size();
    let shoot = |x: i32, y: i32| {
        let aim = GunData {
            x: (x as f32 + 0.5) / w as f32,
            y: (y as f32 + 0.5) / h as f32,
            ..GunData::default()
        };
        let fire = GunData {
            l_button: true,
            ..aim
        };
        send_inputs(&aim, &fire);
        send_inputs(&fire, &aim);
    };
    take(&log);
    // where the layout has the image's far corner: drawn elsewhere, missed
    shoot(1195, 645);
    assert!(!take(&log).iter().any(|l| l.contains("action")));
    // where it is drawn: the action runs
    shoot(drawn.x + drawn.w / 2, drawn.y + drawn.h / 2);
    assert_eq!(
        take(&log)
            .into_iter()
            .filter(|l| l.contains("action"))
            .collect::<Vec<_>>(),
        ["view action video"]
    );
    renderer::set_screen_margin(0, 0);
    window::remove_gui(view.borrow().id());
    window::flush_deferred();
}
