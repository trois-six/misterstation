use super::super::GuiSettings;
use super::*;
use crate::app::system_data;
use crate::app::views::view_controller::{self, test_util::*};
use crate::core::math::Transform;
use crate::core::{installation, mouse, window};

/// A `batocera` theme whose system view holds `body`.
fn theme(body: &str) -> String {
    format!(
        "<theme><formatVersion>7</formatVersion><view name=\"system\">\
         <image name=\"logo\"><path>./logo.png</path></image>\
         <text name=\"art\" extra=\"true\"><text>{{system:name}}</text></text>\
         {body}</view></theme>"
    )
}

/// A 640x480 grid of 3 columns and 2 rows, with `extra` properties.
fn grid(extra: &str) -> String {
    theme(&format!(
        "<imagegrid name=\"imagegrid\"><pos>0 0</pos><size>0.5 0.66667</size>\
         <margin>0 0</margin><autoLayout>3 2</autoLayout>{extra}</imagegrid>\
         <gridtile name=\"default\"><padding>8 8</padding></gridtile>"
    ))
}

const TEXT_LIST: &str = "<textlist name=\"textlist\"><pos>0 0</pos><size>0.5 1</size>\
                         <zIndex>60</zIndex></textlist>";

const NAMES: [&str; 12] = [
    "s00", "s01", "s02", "s03", "s04", "s05", "s06", "s07", "s08", "s09", "s10", "s11",
];

fn view(env: &Env, theme: &str) -> SystemView {
    for name in NAMES {
        env.write(&format!("{name}/theme.xml"), theme);
        add_system(env, name, &["a.nes"]);
    }
    let mut v = SystemView::new();
    v.on_show();
    v.go_to_system(&system_data::system_vector()[0], false);
    v.render(&Transform::IDENTITY);
    v
}

fn cursor(v: &SystemView) -> i32 {
    v.list.cursor
}

/// Presses and releases `button`; the cursor after it.
fn press(v: &mut SystemView, button: &str) -> i32 {
    let config = keyboard();
    assert!(v.input(&config, key(button, 1)), "{button}");
    v.input(&config, key(button, 0));
    cursor(v)
}

/// The name shown by the extra of the selected system, the only one drawn
/// at rest.
fn art(v: &SystemView) -> String {
    let extra = &v.list.entries[usize::try_from(cursor(v)).unwrap()]
        .data
        .background_extras[0];
    extra.borrow().get_value()
}

#[test]
fn the_carousel_stays_without_a_batocera_control() {
    let env = setup();
    // (an ES theme has no such element in its system view)
    let es = grid("").replace("<formatVersion>7", "<formatVersion>6");
    let v = view(&env, &es);
    assert!(v.control.is_none());
    assert!(v.entries().iter().all(|e| e.data.logo.is_some()));

    system_data::SystemData::delete_systems();
    let v = view(&env, &theme(""));
    assert!(v.control.is_none());
    assert_eq!(v.carousel.z_index, 40.0);
}

#[test]
fn the_grid_moves_by_tiles_rows_and_pages() {
    let env = setup();
    let mut v = view(&env, &grid("<zIndex>12</zIndex>"));
    assert!(v.control.is_some());
    assert_eq!(v.carousel.z_index, 12.0);
    // (no carousel logo is made)
    assert!(v.entries().iter().all(|e| e.data.logo.is_none()));

    assert_eq!(press(&mut v, "right"), 1);
    assert_eq!(art(&v), "s01");
    assert_eq!(press(&mut v, "down"), 4);
    assert_eq!(press(&mut v, "up"), 1);
    assert_eq!(press(&mut v, "left"), 0);
    // one tile wraps around, a row or a page stops at the ends
    assert_eq!(press(&mut v, "left"), 11);
    assert_eq!(press(&mut v, "down"), 11);
    assert_eq!(press(&mut v, "right"), 0);
    assert_eq!(press(&mut v, "rightshoulder"), 6);
    assert_eq!(press(&mut v, "rightshoulder"), 11);
    assert_eq!(press(&mut v, "leftshoulder"), 5);
    assert_eq!(art(&v), "s05");
}

#[test]
fn a_held_direction_repeats_until_its_release() {
    let env = setup();
    for body in [grid(""), theme(TEXT_LIST)] {
        system_data::SystemData::delete_systems();
        let mut v = view(&env, &body);
        let config = keyboard();
        assert!(v.input(&config, key("down", 1)));
        let first = cursor(&v);
        v.update(500);
        assert!(cursor(&v) > first);
        assert_eq!(v.list.scroll_velocity, 1);
        assert!(v.is_scrolling());
        v.input(&config, key("down", 0));
        assert_eq!(v.list.scroll_velocity, 0);
        let stopped = cursor(&v);
        v.update(2000);
        assert_eq!(cursor(&v), stopped);
        // hidden while held: it stops too
        assert!(v.input(&config, key("up", 1)));
        v.on_hide();
        let stopped = cursor(&v);
        v.on_show();
        v.update(2000);
        assert_eq!(cursor(&v), stopped);
    }
}

#[test]
fn the_extras_cross_fade_without_a_carousel() {
    let env = setup();
    settings::set_string("TransitionStyle", "auto");
    let mut v = view(&env, &grid(""));
    assert_eq!(v.extra_transition, "fade");
    assert_eq!(v.extra_transition_speed, 350.0);
    assert!(!v.extra_transition_horizontal);
    press(&mut v, "right");
    v.update(100);
    assert_eq!(v.extras_fade_old_cursor.get(), 0);
    assert!(v.extras_fade_opacity() > 0.0);
    assert_eq!(v.extras_cam_offset(), 1.0);
    v.update(250);
    assert_eq!(v.extras_fade_opacity(), 0.0);

    // the view's own transition wins
    system_data::SystemData::delete_systems();
    let slide = grid("").replace(
        "<view name=\"system\">",
        "<view name=\"system\" extraTransition=\"slide\" extraTransitionSpeed=\"100\">",
    );
    let mut v = view(&env, &slide);
    press(&mut v, "right");
    v.update(20);
    let cam = v.extras_cam_offset();
    assert!(cam > 0.0 && cam < 1.0, "{cam}");
    v.update(80);
    assert_eq!(v.extras_cam_offset(), 1.0);
}

#[test]
fn the_text_list_moves_like_a_vertical_carousel() {
    let env = setup();
    let mut v = view(&env, &theme(TEXT_LIST));
    assert_eq!(v.carousel.z_index, 60.0);
    assert_eq!(press(&mut v, "down"), 1);
    assert_eq!(press(&mut v, "up"), 0);
    assert_eq!(press(&mut v, "up"), 11);
    // ten systems without a sort by manufacturer or hardware
    assert_eq!(press(&mut v, "right"), 9);
    assert_eq!(press(&mut v, "left"), 11);
    assert_eq!(press(&mut v, "rightshoulder"), 9);
    assert_eq!(press(&mut v, "leftshoulder"), 11);
    assert_eq!(art(&v), "s11");
    settings::set_bool("QuickSystemSelect", false);
    assert!(!v.input(&keyboard(), key("right", 1)));
    assert_eq!(cursor(&v), 11);
}

#[test]
fn a_text_list_comes_before_a_grid() {
    let env = setup();
    let both = grid("").replace("</view>", &format!("{TEXT_LIST}</view>"));
    let v = view(&env, &both);
    let kind = &v.control.as_ref().unwrap().kind;
    assert!(matches!(kind, Kind::TextList(_)));
}

#[test]
fn actions_and_the_pointer_move_the_grid() {
    let env = setup();
    let mut v = view(&env, &grid(""));
    assert!(v.on_action("next"));
    assert_eq!(cursor(&v), 1);
    assert!(v.on_action("prev"));
    assert!(v.on_action("prev"));
    assert_eq!(cursor(&v), 11);
    v.go_to_system(&system_data::system_vector()[0], false);

    // the wheel: a row a notch, wherever the pointer is
    assert!(v.on_mouse_wheel(-1));
    assert_eq!(cursor(&v), 3);
    assert!(v.on_mouse_wheel(1));
    assert_eq!(cursor(&v), 0);

    // a press on the second tile selects it: the view follows at the next
    // update
    v.render(&Transform::IDENTITY);
    let mut hits = mouse::HitTest::default();
    assert!(v.hit_test(320, 120, &Transform::IDENTITY, &mut hits));
    let grid = v.control.as_ref().unwrap().component();
    let click = |down| grid.borrow_mut().on_mouse_click(1, down, 320, 120);
    assert_eq!(click(true), Some(true));
    assert_eq!(click(false), Some(true));
    v.update(1);
    assert_eq!(cursor(&v), 1);
    // beside the grid: nothing
    assert_eq!(v.on_mouse_click(1, true, 1000, 600), Some(true));
    assert_eq!(v.on_mouse_click(1, false, 1000, 600), Some(true));
    assert!(!mouse::has_mouse_capture(v.id()));
    window::flush_deferred();
    assert_eq!(cursor(&v), 1);
}

#[test]
fn templates_are_bound_to_the_systems() {
    let env = setup();
    let template = "<itemTemplate><text name=\"t\"><text>{grid:label} of {system:fullName}</text>\
                    </text></itemTemplate>";
    let mut v = view(&env, &grid(template));
    v.update(1);
    let Kind::Grid(grid) = &v.control.as_ref().unwrap().kind else {
        panic!("a grid");
    };
    let instance = grid.borrow().template_instance_of(2).unwrap();
    let children = theme_ext::template_extra_children(&instance);
    let text = children[0].borrow().get_value();
    assert_eq!(text, "s02 of s02 full");
}

#[test]
fn the_grid_shows_the_logos_or_the_users_pictures() {
    let env = setup();
    let theme = grid("");
    for name in ["s00", "s01"] {
        env.write(&format!("{name}/logo.png"), "x");
    }
    let home = crate::core::utils::file_system_util::get_home_path();
    let logos = format!("{home}/.emulationstation/logos");
    std::fs::create_dir_all(&logos).unwrap();
    std::fs::write(format!("{logos}/s01.png"), "x").unwrap();
    crate::app::user_logos::reset();
    let v = view(&env, &theme);
    let Kind::Grid(grid) = &v.control.as_ref().unwrap().kind else {
        panic!("a grid");
    };
    let grid = grid.borrow();
    let image = |i: usize| grid.ilist().entries[i].data.texture_path.clone();
    assert!(image(0).ends_with("s00/logo.png"), "{}", image(0));
    assert_eq!(image(1), format!("{logos}/s01.png"));
    drop(grid);
    crate::app::user_logos::reset();
}

/// Nintendo, Sega, Nintendo, NEC, Sega, Nintendo: the groups change the
/// order shown, not the systems'.
fn with_makers(env: &Env, theme: &str) {
    const SYSTEMS: [(&str, &str); 6] = [
        ("nes", "Nintendo"),
        ("md", "Sega"),
        ("snes", "Nintendo"),
        ("pce", "NEC"),
        ("sms", "Sega"),
        ("gb", "Nintendo"),
    ];
    let inner = SYSTEMS.map(|(_, m)| format!("<manufacturer>{m}</manufacturer>"));
    for (name, _) in SYSTEMS {
        env.write(&format!("{name}/a.nes"), "");
        env.write(&format!("{name}/theme.xml"), theme);
    }
    let systems: Vec<_> = std::iter::zip(SYSTEMS, &inner)
        .map(|((name, _), inner)| (name, inner.as_str()))
        .collect();
    settings::set_string("SortSystems", "alpha");
    load_systems(env, &systems);
    assert!(system_data::is_manufacturer_supported());
}

const GROUPS: &str = "<groupBy>manufacturer</groupBy><groupHeight>20</groupHeight>";

#[test]
fn groups_change_the_order_shown_and_replace_the_navigation_bar() {
    let env = setup();
    with_makers(&env, &grid(GROUPS));
    installation::set_batocera_for_test(true);
    crate::app::guis::gui_settings::test_util::clear_stack();
    let mut v = SystemView::new();
    v.on_show();
    let named = |v: &SystemView| v.get_selected().get_name().to_owned();
    let of_maker = |maker: &str| {
        let e = v.entries().iter();
        e.map(|e| &e.object)
            .filter(|s| s.get_system_metadata().manufacturer == maker)
            .map(|s| s.get_name().to_owned())
            .collect::<Vec<_>>()
    };
    let shown = [of_maker("NEC"), of_maker("Nintendo"), of_maker("Sega")];
    let pce = system_data::system_vector()
        .into_iter()
        .find(|s| s.get_name() == "pce");
    v.go_to_system(&pce.unwrap(), false);
    v.render(&Transform::IDENTITY);

    // tile by tile through the groups, the view on the same system
    let mut seen = vec![named(&v)];
    for _ in 1..6 {
        press(&mut v, "right");
        assert_eq!(art(&v), named(&v));
        seen.push(named(&v));
    }
    assert_eq!(seen, shown.concat());
    // a page (two rows) up from the last group: the first one
    press(&mut v, "leftshoulder");
    assert_eq!(named(&v), "pce");
    press(&mut v, "rightshoulder");
    assert!(shown[2].contains(&named(&v)));

    // no navigation bar, no prompt for it, none to choose
    assert!(!v.input(
        &keyboard(),
        key(crate::core::input_config::button_back(), 1)
    ));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 0);
    let prompts = v.get_help_prompts();
    assert!(!prompts.iter().any(|p| p.1 == "navigation bar"));
    assert!(!prompts.iter().any(|p| p.1 == "choose"));
    drop(v);
    unload_systems();
}

#[test]
fn a_grid_without_groups_keeps_the_navigation_bar() {
    let env = setup();
    with_makers(&env, &grid(""));
    installation::set_batocera_for_test(true);
    crate::app::guis::gui_settings::test_util::clear_stack();
    let mut v = SystemView::new();
    v.on_show();
    assert!(v.get_help_prompts().iter().any(|p| p.1 == "navigation bar"));
    assert!(v.input(
        &keyboard(),
        key(crate::core::input_config::button_back(), 1)
    ));
    window::flush_deferred();
    let top = window::peek_gui().unwrap();
    assert!(top.borrow().as_any().is::<GuiSettings>());
    crate::app::guis::gui_settings::test_util::clear_stack();
    drop(v);
    unload_systems();
}

/// The way to a game list and back, and a reload of the themes.
#[test]
fn the_grid_keeps_its_system_in_the_view_controller() {
    let env = setup();
    with_makers(&env, &grid(GROUPS));
    settings::set_string("TransitionStyle", "instant");
    view_controller::init();
    let vc = view_controller::get();
    let system = system_data::system_vector()[4].clone();
    vc.go_to_system_view(&system);
    vc.update(1);
    let selected = || {
        vc.get_system_list_view()
            .borrow()
            .get_selected_system()
            .get_name()
            .to_owned()
    };
    assert_eq!(selected(), system.get_name());
    vc.go_to_game_list(&system);
    vc.update(1);
    vc.go_to_system_view(&system);
    vc.update(1);
    assert_eq!(selected(), system.get_name());

    let old = vc.get_system_list_view();
    vc.reload_all(false);
    window::flush_deferred();
    assert!(!Rc::ptr_eq(&old, &vc.get_system_list_view()));
    assert_eq!(selected(), system.get_name());
    drop(old);
    view_controller::deinit();
    window::flush_deferred();
    unload_systems();
}

#[test]
fn a_grouped_text_list_shows_another_order_than_the_systems() {
    let env = setup();
    let groups = "<groupBy>{system:name} == 's05' ? 'first' : 'others'</groupBy>";
    let list = TEXT_LIST.replace("</textlist>", &format!("{groups}</textlist>"));
    let mut v = view(&env, &theme(&list));
    assert_eq!(cursor(&v), 0);
    // s05, then the others: one above the first of them
    assert_eq!(press(&mut v, "up"), 5);
    assert_eq!(art(&v), "s05");
    assert_eq!(press(&mut v, "down"), 0);
    // ten systems further, in the systems' order
    assert_eq!(press(&mut v, "right"), 10);
    v.go_to_system(&system_data::system_vector()[5], false);
    v.render(&Transform::IDENTITY);
    assert_eq!(cursor(&v), 5);
    assert_eq!(press(&mut v, "down"), 0);
}
