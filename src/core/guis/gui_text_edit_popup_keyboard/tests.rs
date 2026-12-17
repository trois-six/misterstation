#![allow(unsafe_code)]

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::core::backend::keycodes::{
    SDLK_DOWN, SDLK_LEFT, SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_RETURN, SDLK_RIGHT, SDLK_UP, SDLK_s,
    SDLK_x, SDLK_y,
};
use crate::core::components::test_util;
use crate::core::guis::gui_text_edit_popup::{self, GuiTextEditPopup};
use crate::core::input_config::InputType;
use layouts::{KB_DE, KB_ES, KB_FR, KB_IT, KB_JA, KB_KR, KB_PT, KB_PT_BR, KB_US};

type Log = Rc<RefCell<Vec<String>>>;

const BACKSPACE: i32 = 8;

fn keyboard() -> InputConfig {
    let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
    let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
    cfg.map_input("a", key(SDLK_RETURN));
    cfg.map_input("b", key(BACKSPACE));
    cfg.map_input("x", key(SDLK_x));
    cfg.map_input("y", key(SDLK_y));
    cfg.map_input("start", key(SDLK_s));
    cfg.map_input("pageup", key(SDLK_PAGEUP));
    cfg.map_input("pagedown", key(SDLK_PAGEDOWN));
    cfg.map_input("up", key(SDLK_UP));
    cfg.map_input("down", key(SDLK_DOWN));
    cfg.map_input("left", key(SDLK_LEFT));
    cfg.map_input("right", key(SDLK_RIGHT));
    cfg
}

fn press(cfg: &InputConfig, id: i32) {
    window::input(
        cfg,
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, false),
    );
    window::input(
        cfg,
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, 0, false),
    );
}

fn callback(log: &Log) -> OkCallback {
    let log = log.clone();
    Rc::new(move |value: &str| {
        log.borrow_mut().push(format!(
            "ok {value:?} stack={}",
            window::get_gui_stack_size()
        ));
    })
}

fn clear_stack() {
    while let Some(id) = window::peek_gui_id() {
        window::remove_gui(id);
    }
    window::flush_deferred();
}

/// Pushes a keyboard and returns its text field and a reader of its state.
fn push(popup: GuiTextEditPopupKeyboard) -> Rc<RefCell<GuiTextEditPopupKeyboard>> {
    let popup = gui_component::make(popup);
    window::push_gui(popup.clone());
    window::flush_deferred();
    popup
}

fn value(popup: &Rc<RefCell<GuiTextEditPopupKeyboard>>) -> String {
    popup.borrow().text().borrow().get_value()
}

fn setup() -> (crate::core::test_lock::TestLock, InputConfig, Log) {
    let lock = crate::core::test_lock::lock();
    test_util::screen();
    clear_stack();
    (lock, keyboard(), Log::default())
}

/// The first-layer label of the key at a cell.
fn label_at(popup: &GuiTextEditPopupKeyboard, cell: Vec2i) -> String {
    let key = &popup.keys[popup.key_at(cell).unwrap()];
    let any = key.button.borrow();
    let button = any.as_any().downcast_ref::<KeyButton>().unwrap();
    button.label().to_owned()
}

#[test]
fn layouts_follow_the_language() {
    assert!(std::ptr::eq(layout_for_language(""), &raw const KB_US));
    assert!(std::ptr::eq(layout_for_language("en_US"), &raw const KB_US));
    assert!(std::ptr::eq(layout_for_language("fr_FR"), &raw const KB_FR));
    assert!(std::ptr::eq(layout_for_language("FR_ca"), &raw const KB_FR));
    assert!(std::ptr::eq(layout_for_language("fr"), &raw const KB_FR));
    assert!(std::ptr::eq(layout_for_language("ko_KR"), &raw const KB_KR));
    // MiSTerStation's additions
    assert!(std::ptr::eq(layout_for_language("de_DE"), &raw const KB_DE));
    assert!(std::ptr::eq(layout_for_language("de_CH"), &raw const KB_DE));
    assert!(std::ptr::eq(layout_for_language("de"), &raw const KB_DE));
    assert!(std::ptr::eq(layout_for_language("es_ES"), &raw const KB_ES));
    assert!(std::ptr::eq(layout_for_language("es_MX"), &raw const KB_ES));
    assert!(std::ptr::eq(layout_for_language("it_IT"), &raw const KB_IT));
    assert!(std::ptr::eq(layout_for_language("pt_PT"), &raw const KB_PT));
    assert!(std::ptr::eq(layout_for_language("pt"), &raw const KB_PT));
    assert!(std::ptr::eq(
        layout_for_language("pt_BR"),
        &raw const KB_PT_BR
    ));
    assert!(std::ptr::eq(
        layout_for_language("PT_br"),
        &raw const KB_PT_BR
    ));
    assert!(std::ptr::eq(
        layout_for_language("pt_BR.UTF-8"),
        &raw const KB_PT_BR
    ));
    assert!(std::ptr::eq(layout_for_language("ja_JP"), &raw const KB_JA));
    assert!(std::ptr::eq(layout_for_language("nl_NL"), &raw const KB_US));
    assert!(std::ptr::eq(layout_for_language("br_FR"), &raw const KB_US));

    let (_lock, _cfg, log) = setup();
    crate::core::settings::set_string("Language", "fr_FR");
    let popup = GuiTextEditPopupKeyboard::new("t", "", callback(&log), false);
    assert_eq!(label_at(&popup, Vec2i::new(0, 0)), "&");
    assert_eq!(label_at(&popup, Vec2i::new(0, 1)), "a");
    crate::core::system_conf::set("system.language", "ko_KR");
    let popup = GuiTextEditPopupKeyboard::new("t", "", callback(&log), false);
    assert_eq!(label_at(&popup, Vec2i::new(0, 1)), "ㅂ");
}

#[test]
fn a_single_line_keyboard_opens_with_a_zoom_and_a_fade() {
    let (_lock, _cfg, log) = setup();
    let mut popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_US);
    let rest = popup.get_position();
    assert!(popup.is_opening());
    assert_eq!((popup.get_scale(), popup.get_opacity()), (0.0, 0));
    popup.update(100);
    assert!(popup.get_scale() > 0.0 && popup.get_scale() < 1.0);
    assert!(popup.get_opacity() > 0 && popup.get_opacity() < 255);
    popup.update(300);
    assert!(!popup.is_opening());
    assert_eq!((popup.get_scale(), popup.get_opacity()), (1.0, 255));
    assert_eq!(popup.get_position(), rest);

    // a multi-line one appears at once, as in Batocera
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), true, &KB_US);
    assert!(!popup.is_opening());
    assert_eq!(popup.get_scale(), 1.0);
}

#[test]
fn keys_and_spans() {
    let (_lock, _cfg, log) = setup();
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_US);
    // 13 + 13 + 12 + 12 + 4 keys
    assert_eq!(popup.keys.len(), 54);
    let span = |cell: Vec2i| {
        let k = &popup.keys[popup.key_at(cell).unwrap()];
        (k.pos, k.span)
    };
    let v = Vec2i::new;
    // DEL, OK over two rows, ALT, SHIFT, SPACE, RESET, CANCEL
    assert_eq!(span(v(12, 0)), (v(12, 0), v(1, 1)));
    assert_eq!(span(v(12, 2)), (v(12, 1), v(1, 2)));
    assert_eq!(span(v(12, 3)), (v(11, 3), v(2, 1)));
    assert_eq!(span(v(1, 4)), (v(0, 4), v(2, 1)));
    assert_eq!(span(v(8, 4)), (v(2, 4), v(7, 1)));
    assert_eq!(span(v(10, 4)), (v(9, 4), v(2, 1)));
    assert_eq!(span(v(12, 4)), (v(11, 4), v(2, 1)));

    assert_eq!(label_at(&popup, v(12, 0)), ICON_DEL);
    assert_eq!(label_at(&popup, v(12, 1)), ICON_OK);
    assert_eq!(label_at(&popup, v(11, 3)), ICON_ALT);
    assert_eq!(label_at(&popup, v(0, 4)), ICON_SHIFT);
    assert_eq!(label_at(&popup, v(2, 4)), " ");
    assert_eq!(label_at(&popup, v(9, 4)), "RESET");
    assert_eq!(label_at(&popup, v(11, 4)), "CANCEL");
    // the keyboard starts on its first key, the popup on the text
    assert_eq!(popup.keyboard_cursor(), v(0, 0));
    assert_eq!(popup.grid.borrow().cursor(), v(0, 1));
}

#[test]
fn word_keys_show_their_translation() {
    use crate::core::locale::{self, Catalog};
    let (_lock, _cfg, log) = setup();
    let po = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n\
              msgid \"RESET\"\nmsgstr \"RAZ\"\n\nmsgid \"CANCEL\"\nmsgstr \"ANNULER\"\n";
    locale::set_catalog(Some(Box::leak(Box::new(Catalog::parse("fr", po)))));
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "t",
        "abc",
        callback(&log),
        false,
        &KB_FR,
    ));
    let key = |cell: Vec2i| {
        let p = popup.borrow();
        let key = &p.keys[p.key_at(cell).unwrap()];
        key.button.clone()
    };
    let press_key = |cell: Vec2i| {
        let button = key(cell);
        let any = button.borrow();
        any.as_any().downcast_ref::<KeyButton>().unwrap().press();
    };
    let v = Vec2i::new;
    assert_eq!(label_at(&popup.borrow(), v(9, 4)), "RAZ");
    assert_eq!(label_at(&popup.borrow(), v(11, 4)), "ANNULER");
    // they still reset and cancel
    press_key(v(9, 4));
    assert_eq!(*log.borrow(), ["ok \"\" stack=1"]);
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "t",
        "abc",
        callback(&log),
        false,
        &KB_FR,
    ));
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 1);
    let cancel = {
        let p = popup.borrow();
        p.keys[p.key_at(v(11, 4)).unwrap()].button.clone()
    };
    cancel
        .borrow()
        .as_any()
        .downcast_ref::<KeyButton>()
        .unwrap()
        .press();
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), 0);
    assert_eq!(log.borrow().len(), 1);
    locale::set_catalog(None);
}

#[test]
fn layout_on_a_720p_screen() {
    let (_lock, _cfg, log) = setup();
    let popup = GuiTextEditPopupKeyboard::with_layout("rename", "x", callback(&log), false, &KB_US);
    assert_eq!(popup.title.borrow().text(), "RENAME");
    let size = popup.get_size();
    assert!((size.x - 1280.0 * 0.78).abs() < 1e-3);
    assert!((size.y - 720.0 * 0.6).abs() < 1e-3);
    let position = popup.get_position();
    assert!((position.x - (1280.0 - size.x) / 2.0).abs() < 1e-3);
    assert!((position.y - (720.0 - size.y) / 2.0).abs() < 1e-3);

    let (px, py) = (1280.0 * 0.02, 1280.0 * 0.01);
    let font_height = popup
        .text
        .borrow()
        .get_font()
        .get_height(DEFAULT_LINE_SPACING);
    assert_eq!(
        popup.text.borrow().get_size(),
        Vec2::new(size.x - 2.0 * px, font_height)
    );
    let title_height = popup
        .title
        .borrow()
        .get_font()
        .unwrap()
        .get_height(DEFAULT_LINE_SPACING);
    let r0 = title_height + py;
    let r1 = font_height + 2.0 * py;
    let grid = popup.grid.borrow();
    assert!((grid.get_row_height(0) - r0).abs() < 1e-3);
    assert!((grid.get_row_height(1) - r1).abs() < 1e-3);
    // the text is centered in its row
    assert!((popup.text.borrow().get_position().y - (r0 + py)).abs() < 1e-3);
    // the keyboard fills the rest, less the paddings
    let keyboard = popup.keyboard_grid.borrow();
    assert!((keyboard.get_size().x - (size.x - 2.0 * px)).abs() < 1e-3);
    assert!((keyboard.get_size().y - (size.y - r0 - r1 - py)).abs() < 1e-3);
    assert!((keyboard.get_position().x - px).abs() < 1e-3);
    assert!((keyboard.get_position().y - (r0 + r1)).abs() < 1e-3);
    // a key: one cell, its box inside the padding
    let key = &popup.keys[popup.key_at(Vec2i::new(0, 0)).unwrap()];
    let cell = Vec2::new(keyboard.get_size().x / 13.0, keyboard.get_size().y / 5.0);
    let key_size = key.button.borrow().get_size();
    assert!((key_size.x - cell.x).abs() < 1e-3 && (key_size.y - cell.y).abs() < 1e-3);
    drop((grid, keyboard));

    // multi-line: four lines high, the popup grows by three lines
    let popup = GuiTextEditPopupKeyboard::with_layout("notes", "abc", callback(&log), true, &KB_US);
    assert_eq!(popup.text.borrow().get_size().y, font_height * 4.0);
    assert!((popup.get_size().y - (720.0 * 0.6 + 3.0 * font_height)).abs() < 1e-3);
    assert_eq!(popup.text.borrow().cursor(), 0);
    assert_eq!(label_at(&popup, Vec2i::new(12, 1)), ICON_OK);

    // small screens (decided on the output): full screen, with any theme
    use crate::core::theme_data::environment::{self as env, ThemeEnvironment};
    renderer::set_screen_size(320, 240);
    env::set_environment(ThemeEnvironment {
        small_screen: true,
        ..ThemeEnvironment::default()
    });
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_US);
    assert_eq!(popup.get_size(), Vec2::new(320.0, 240.0));
    assert_eq!(popup.get_position(), Vec3::ZERO);
    // `FullScreenMenu` false: the keyboard's size again
    crate::core::settings::set_string("FullScreenMenu", "false");
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_US);
    assert_eq!(popup.get_size().x, 320.0 * 0.78);
    crate::core::settings::set_string("FullScreenMenu", "");
    env::set_environment(ThemeEnvironment::default());
    test_util::screen();
}

#[test]
fn typing_with_the_keys() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "ab",
        callback(&log),
        false,
        &KB_US,
    ));
    assert_eq!(popup.borrow().text().borrow().cursor(), 2);

    // down to the keyboard, "1"
    press(&cfg, SDLK_DOWN);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(0, 0));
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ab1");
    // SHIFT with Y: "!", then back
    press(&cfg, SDLK_y);
    assert!(popup.borrow().is_shifted());
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ab1!");
    press(&cfg, SDLK_y);
    // ALT GR, through its key: the third layer
    for _ in 0..3 {
        press(&cfg, SDLK_DOWN);
    }
    press(&cfg, SDLK_RIGHT); // ~ z x ... ? then ALT at column 11
    for _ in 0..10 {
        press(&cfg, SDLK_RIGHT);
    }
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(11, 3));
    press(&cfg, SDLK_y); // SHIFT on, released by ALT
    press(&cfg, SDLK_RETURN);
    assert!(popup.borrow().is_alted());
    assert!(!popup.borrow().is_shifted());
    press(&cfg, SDLK_UP);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(11, 2));
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ab1!¡");
    // an empty key types nothing
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_LEFT);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(10, 3));
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ab1!¡");
    // DEL
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_RIGHT);
    press(&cfg, SDLK_RIGHT);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(12, 0));
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ab1!");
    // L deletes, R adds a space
    press(&cfg, SDLK_PAGEUP);
    press(&cfg, SDLK_PAGEDOWN);
    assert_eq!(value(&popup), "ab1 ");
    assert!(log.borrow().is_empty());

    // OK: the callback runs before the popup closes
    press(&cfg, SDLK_DOWN);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(12, 1));
    press(&cfg, SDLK_RETURN);
    assert_eq!(*log.borrow(), ["ok \"ab1 \" stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);
}

#[test]
fn the_text_field_edits_like_es() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "ab",
        callback(&log),
        false,
        &KB_US,
    ));
    press(&cfg, SDLK_RETURN);
    assert!(popup.borrow().text().borrow().is_editing());
    window::text_input("c");
    // while editing, the text field takes every input: B does not close
    press(&cfg, BACKSPACE);
    assert_eq!(window::get_gui_stack_size(), 1);
    press(&cfg, SDLK_RETURN);
    assert!(!popup.borrow().text().borrow().is_editing());
    assert_eq!(value(&popup), "abc");

    // START accepts
    press(&cfg, SDLK_s);
    assert_eq!(*log.borrow(), ["ok \"abc\" stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);
}

#[test]
fn closing_and_resetting() {
    let (_lock, cfg, log) = setup();
    let open = || {
        push(GuiTextEditPopupKeyboard::with_layout(
            "name",
            "abc",
            callback(&log),
            false,
            &KB_US,
        ))
    };

    // B closes without the callback
    open();
    window::input(
        &cfg,
        Input::new(DEVICE_KEYBOARD, InputType::Key, BACKSPACE, 0, false),
    );
    assert_eq!(window::get_gui_stack_size(), 1);
    press(&cfg, BACKSPACE);
    assert_eq!(window::get_gui_stack_size(), 0);

    // escape, but not its release (Batocera bug fixed)
    open();
    window::input(
        &cfg,
        Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_ESCAPE, 0, false),
    );
    assert_eq!(window::get_gui_stack_size(), 1);
    press(&cfg, SDLK_ESCAPE);
    assert_eq!(window::get_gui_stack_size(), 0);
    assert!(log.borrow().is_empty());

    // X: an empty text
    open();
    press(&cfg, SDLK_x);
    assert_eq!(*log.borrow(), ["ok \"\" stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);

    // the RESET and CANCEL keys
    let popup = open();
    press(&cfg, SDLK_UP); // up from the text: the keyboard
    for _ in 0..4 {
        press(&cfg, SDLK_DOWN);
    }
    // ES's grid: right from SHIFT, whose next cell is SHIFT again, searches
    // the column above
    press(&cfg, SDLK_RIGHT);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(1, 3));
    for _ in 0..8 {
        press(&cfg, SDLK_RIGHT);
    }
    press(&cfg, SDLK_DOWN);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(9, 4));
    assert_eq!(window::get_gui_stack_size(), 1);
    press(&cfg, SDLK_RETURN);
    assert_eq!(window::get_gui_stack_size(), 0);
    assert_eq!(log.borrow().len(), 2);
    assert_eq!(log.borrow()[1], "ok \"\" stack=1");

    let popup = open();
    press(&cfg, SDLK_UP);
    for _ in 0..4 {
        press(&cfg, SDLK_DOWN);
    }
    press(&cfg, SDLK_LEFT); // wraps to CANCEL
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(12, 4));
    press(&cfg, SDLK_RETURN);
    assert_eq!(window::get_gui_stack_size(), 0);
    assert_eq!(log.borrow().len(), 2);
}

#[test]
fn moving_wraps_around_the_keyboard() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "",
        callback(&log),
        false,
        &KB_US,
    ));
    let cursor = || popup.borrow().keyboard_cursor();
    let on_text = || popup.borrow().grid.borrow().cursor() == Vec2i::new(0, 1);

    // up from the text: the keyboard; down from its last row: the text
    press(&cfg, SDLK_UP);
    assert!(!on_text());
    assert_eq!(cursor(), Vec2i::new(0, 0));
    press(&cfg, SDLK_UP);
    assert!(on_text());
    for _ in 0..5 {
        press(&cfg, SDLK_DOWN);
    }
    assert_eq!(cursor(), Vec2i::new(0, 4));
    press(&cfg, SDLK_DOWN);
    assert!(on_text());
    // left / right on the text field do nothing
    press(&cfg, SDLK_LEFT);
    assert!(on_text());

    // the cursor lands on the exact cell, even inside a wide key
    press(&cfg, SDLK_UP);
    assert_eq!(cursor(), Vec2i::new(0, 4));
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_UP);
    assert_eq!(cursor(), Vec2i::new(0, 2));
    press(&cfg, SDLK_LEFT);
    assert_eq!(cursor(), Vec2i::new(12, 2));
    press(&cfg, SDLK_LEFT);
    assert_eq!(cursor(), Vec2i::new(11, 2));
    press(&cfg, SDLK_RIGHT);
    press(&cfg, SDLK_RIGHT);
    assert_eq!(cursor(), Vec2i::new(0, 2));
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_LEFT);
    assert_eq!(cursor(), Vec2i::new(12, 3));
    // so up goes to OK (column 12), not "|" (column 11)
    press(&cfg, SDLK_UP);
    assert_eq!(cursor(), Vec2i::new(12, 2));
    assert_eq!(label_at(&popup.borrow(), cursor()), ICON_OK);
}

#[test]
fn multi_line_ok_with_shift_adds_a_line() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "notes",
        "a",
        callback(&log),
        true,
        &KB_US,
    ));
    popup.borrow().text().borrow_mut().set_cursor(1);
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_LEFT);
    press(&cfg, SDLK_DOWN);
    assert_eq!(popup.borrow().keyboard_cursor(), Vec2i::new(12, 1));
    press(&cfg, SDLK_y);
    assert_eq!(label_at(&popup.borrow(), Vec2i::new(12, 1)), ICON_NEWLINE);
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "a\n");
    assert!(log.borrow().is_empty());
    press(&cfg, SDLK_y);
    press(&cfg, SDLK_RETURN);
    assert_eq!(*log.borrow(), ["ok \"a\\n\" stack=1"]);
}

#[test]
fn help_prompts() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "",
        callback(&log),
        false,
        &KB_US,
    ));
    let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let extra = [
        p("x", "RESET"),
        p("y", "SHIFT"),
        p("start", "OK"),
        p("b", "BACK"),
        p("r", "SPACE"),
        p("l", "DELETE"),
    ];
    let prompts = popup.borrow_mut().get_help_prompts();
    assert_eq!(prompts[..2], [p("a", "edit"), p("up/down", "choose")]);
    assert_eq!(prompts[2..], extra);

    press(&cfg, SDLK_DOWN);
    let prompts = popup.borrow_mut().get_help_prompts();
    assert_eq!(
        prompts[..2],
        [p("a", "1"), p("up/down/left/right", "choose")]
    );
    assert_eq!(prompts[2..], extra);
    // the label of the current layer
    press(&cfg, SDLK_y);
    assert_eq!(popup.borrow_mut().get_help_prompts()[0], p("a", "!"));
    for _ in 0..4 {
        press(&cfg, SDLK_DOWN);
    }
    assert_eq!(
        popup.borrow_mut().get_help_prompts()[0],
        p("a", "SHIFTS FOR UPPER, LOWER, AND SPECIAL")
    );
    clear_stack();
}

#[test]
fn rendering_highlights_the_focused_and_toggled_keys() {
    let (_lock, cfg, log) = setup();
    let rec = test_util::Recorder::install(1280, 720);
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "",
        callback(&log),
        false,
        &KB_US,
    ));
    let look = |cell: Vec2i| {
        let p = popup.borrow();
        let key = &p.keys[p.key_at(cell).unwrap()];
        let any = key.button.borrow();
        let b = any.as_any().downcast_ref::<KeyButton>().unwrap();
        (
            (b.r#box.get_image_path().to_owned(), b.box_look.1),
            b.cache_label.clone(),
        )
    };
    window::render();
    rec.frame();
    // Batocera's default menu theme: the text color, the selector color
    assert_eq!(
        look(Vec2i::new(0, 0)),
        ((":/button.png".to_owned(), 0x777777FF), "1".to_owned())
    );

    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_y);
    window::render();
    rec.frame();
    assert_eq!(
        look(Vec2i::new(0, 0)),
        (
            (":/button_filled.png".to_owned(), 0x878787FF),
            "!".to_owned()
        )
    );
    assert_eq!(
        look(Vec2i::new(0, 4)).0,
        (":/button_filled.png".to_owned(), KEY_BOX_COLOR_TOGGLED)
    );
    clear_stack();
    test_util::screen();
}

#[test]
fn korean_jamo_compose_into_syllables() {
    let (_lock, _cfg, log) = setup();
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_KR);
    let text = popup.text().clone();
    let typed = |keys: &[&str]| {
        text.borrow_mut().set_value("");
        text.borrow_mut().set_cursor(0);
        for k in keys {
            type_text(&text, k);
        }
        text.borrow().get_value()
    };

    assert_eq!(typed(&["ㅎ", "ㅏ", "ㄴ"]), "한");
    assert_eq!(typed(&["ㄱ", "ㅡ", "ㄹ"]), "글");
    // a final moves to the next syllable before a vowel
    assert_eq!(typed(&["ㅎ", "ㅏ", "ㄴ", "ㄱ", "ㅡ", "ㄹ"]), "한글");
    assert_eq!(typed(&["ㄱ", "ㅏ", "ㄱ", "ㅏ"]), "가가");
    // double finals and vowels
    assert_eq!(typed(&["ㄷ", "ㅏ", "ㄹ", "ㄱ"]), "닭");
    assert_eq!(typed(&["ㄷ", "ㅏ", "ㄹ", "ㄱ", "ㅏ"]), "달가");
    assert_eq!(typed(&["ㄱ", "ㅗ", "ㅏ"]), "과");
    assert_eq!(typed(&["ㅗ", "ㅏ"]), "ㅘ");
    assert_eq!(typed(&["ㄱ", "ㅅ"]), "ㄳ");
    assert_eq!(typed(&["ㄱ", "ㅅ", "ㅏ"]), "ㄱ사");
    // ㄸ is never a final; vowels after vowels stay apart
    assert_eq!(typed(&["ㄱ", "ㅏ", "ㄸ"]), "가ㄸ");
    assert_eq!(typed(&["ㅏ", "ㄱ"]), "ㅏㄱ");
    assert_eq!(typed(&["ㅏ", "ㅏ"]), "ㅏㅏ");
    // after other text, nothing composes
    assert_eq!(typed(&["a", "ㅏ"]), "aㅏ");
    // delete removes one character
    assert_eq!(typed(&["ㅎ", "ㅏ", "ㄴ", "\x08"]), "");
    assert_eq!(typed(&["\x08", "a", "b", "\x08"]), "a");
}

#[test]
fn shifted_korean_releases_shift() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "t",
        "",
        callback(&log),
        false,
        &KB_KR,
    ));
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_DOWN);
    // ㅂ, shifted ㅃ
    press(&cfg, SDLK_y);
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ㅃ");
    assert!(!popup.borrow().is_shifted());
    // a shifted symbol keeps SHIFT
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_y);
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ㅃ!");
    assert!(popup.borrow().is_shifted());
    clear_stack();
}

#[test]
fn a_password_shows_the_key_typed_for_a_moment() {
    let (_lock, cfg, log) = setup();
    let dot = crate::core::components::text_edit_component::PASSWORD_DOT.to_string();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "password",
        "ab",
        callback(&log),
        false,
        &KB_US,
    ));
    let text = popup.borrow().text().clone();
    text.borrow_mut().set_password(true);
    assert_eq!(text.borrow().shown_text(), dot.repeat(2));

    // "1" from its key, then masked after a second of frames
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ab1");
    assert_eq!(text.borrow().shown_text(), format!("{}1", dot.repeat(2)));
    window::update(999);
    assert_eq!(text.borrow().shown_text(), format!("{}1", dot.repeat(2)));
    window::update(1);
    assert_eq!(text.borrow().shown_text(), dot.repeat(3));
    // R types a space: shown too; L deletes: all masked at once
    press(&cfg, SDLK_PAGEDOWN);
    assert_eq!(text.borrow().shown_text(), format!("{} ", dot.repeat(3)));
    press(&cfg, SDLK_PAGEUP);
    assert_eq!(text.borrow().shown_text(), dot.repeat(3));

    // the value is accepted unmasked
    press(&cfg, SDLK_s);
    assert_eq!(*log.borrow(), ["ok \"ab1\" stack=1"]);
    clear_stack();
}

#[test]
fn a_password_shows_composed_and_changed_characters() {
    let (_lock, _cfg, log) = setup();
    let dot = crate::core::components::text_edit_component::PASSWORD_DOT.to_string();
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_KR);
    let text = popup.text().clone();
    text.borrow_mut().set_password(true);
    // Korean: the composed syllable is what shows
    type_text(&text, "ㄱ");
    assert_eq!(text.borrow().shown_text(), "ㄱ");
    type_text(&text, "ㅏ");
    assert_eq!(text.borrow().get_value(), "가");
    assert_eq!(text.borrow().shown_text(), "가");
    type_text(&text, "x");
    assert_eq!(text.borrow().shown_text(), format!("{dot}x"));
    // Japanese mark key: the changed kana shows
    text.borrow_mut().set_value("か");
    text.borrow_mut()
        .set_cursor(crate::core::components::text_edit_component::NPOS);
    assert_eq!(text.borrow().shown_text(), dot);
    type_text(&text, KANA_MARK);
    assert_eq!(text.borrow().get_value(), "が");
    assert_eq!(text.borrow().shown_text(), "が");
    drop(popup);
}

#[test]
fn the_factory_builds_the_keyboard() {
    let (_lock, cfg, log) = setup();
    // the default, in test builds too
    assert!(gui_text_edit_popup::uses_keyboard());

    let popup = GuiTextEditPopup::new("name", "abc", callback(&log), false);
    assert!(popup.keyboard().is_some());
    assert!(popup.es().is_none());
    assert!(!popup.is_multi_line());
    assert_eq!(popup.text().borrow().get_value(), "abc");
    assert!((popup.get_size().x - 1280.0 * 0.78).abs() < 1e-3);
    let id = popup.id();
    assert_eq!(popup.keyboard().unwrap().id(), id);
    window::push_gui(gui_component::make(popup));
    window::flush_deferred();
    assert!(
        window::peek_gui()
            .unwrap()
            .borrow()
            .as_any()
            .is::<GuiTextEditPopup>()
    );
    // input reaches the keyboard; its OK removes the wrapper
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_RETURN);
    press(&cfg, SDLK_s);
    assert_eq!(*log.borrow(), ["ok \"abc1\" stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);

    let popup = GuiTextEditPopup::new_ex("notes", "", callback(&log), true, "SAVE");
    assert!(popup.is_multi_line());

    // Batocera's UseOSK off: ES's popup
    crate::core::settings::set_bool("UseOSK", false);
    assert!(!gui_text_edit_popup::uses_keyboard());
    let popup = GuiTextEditPopup::new("name", "abc", callback(&log), false);
    assert!(popup.es().is_some());
    crate::core::settings::set_bool("UseOSK", true);

    gui_text_edit_popup::set_use_keyboard(false);
    let popup = GuiTextEditPopup::new("name", "abc", callback(&log), false);
    assert!(popup.es().is_some());
    gui_text_edit_popup::set_use_keyboard(true);
}

/// Every layout, with its name.
const LAYOUTS: [(&str, &Layout); 9] = [
    ("us", &KB_US),
    ("fr", &KB_FR),
    ("ko", &KB_KR),
    ("de", &KB_DE),
    ("es", &KB_ES),
    ("it", &KB_IT),
    ("pt", &KB_PT),
    ("pt_BR", &KB_PT_BR),
    ("ja", &KB_JA),
];

/// The layouts added by MiSTerStation: every key types on every layer.
const ADDED: [&str; 6] = ["de", "es", "it", "pt", "pt_BR", "ja"];

fn is_special(label: &str) -> bool {
    matches!(
        label,
        "DEL" | "OK" | "ALT" | "SHIFT" | "SPACE" | "RESET" | "CANCEL" | "-rowspan-" | "-colspan-"
    )
}

#[test]
fn layout_rows_are_consistent() {
    let (_lock, _cfg, log) = setup();
    let v = Vec2i::new;
    for (name, layout) in LAYOUTS {
        let rows = layout.len() / BUTTON_LAYER_SIZE;
        assert_eq!(rows, 5, "{name}");
        let mut typed = Vec::new();
        for row in 0..rows {
            let layers = &layout[row * BUTTON_LAYER_SIZE..(row + 1) * BUTTON_LAYER_SIZE];
            // the special keys are the same on every layer
            for (col, &plain) in layers[0].iter().enumerate() {
                for layer in &layers[1..] {
                    assert_eq!(
                        is_special(plain),
                        is_special(layer[col]),
                        "{name} row {row} col {col}"
                    );
                    if is_special(plain) {
                        assert_eq!(plain, layer[col], "{name} row {row} col {col}");
                    }
                }
            }
            typed.push(layers[0].iter().filter(|k| !is_special(k)).count());
            // plain and SHIFT type everywhere; the added layouts on every
            // layer
            let full = if ADDED.contains(&name) { 4 } else { 2 };
            for (l, layer) in layers[..full].iter().enumerate() {
                for (col, &k) in layer.iter().enumerate() {
                    assert!(!k.is_empty(), "{name} row {row} layer {l} col {col}");
                }
            }
            // no character twice in a layer
            for (l, layer) in layers.iter().enumerate() {
                for (col, &k) in layer.iter().enumerate() {
                    if !k.is_empty() && !is_special(k) {
                        let same = (0..rows)
                            .flat_map(|r| layout[r * BUTTON_LAYER_SIZE + l].iter())
                            .filter(|&&o| o == k)
                            .count();
                        assert_eq!(same, 1, "{name} {k:?} row {row} layer {l} col {col}");
                    }
                }
            }
        }
        // 12 / 12 / 12 / 11 typing keys (Japanese: 12, ALT GR one column)
        let row3 = if name == "ja" { 12 } else { 11 };
        assert_eq!(typed, [12, 12, 12, row3, 0], "{name}");
        assert_eq!(layout[16..], KB_US[16..], "{name}: the last row");

        // the keys cover every cell of the grid once
        let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, layout);
        for y in 0..5 {
            for x in 0..KEYS_PER_ROW as i32 {
                let covering = popup
                    .keys
                    .iter()
                    .filter(|k| {
                        x >= k.pos.x
                            && y >= k.pos.y
                            && x < k.pos.x + k.span.x
                            && y < k.pos.y + k.span.y
                    })
                    .count();
                assert_eq!(covering, 1, "{name} cell {x},{y}");
            }
        }
        let span = |cell: Vec2i| {
            let k = &popup.keys[popup.key_at(cell).unwrap()];
            (k.pos, k.span)
        };
        assert_eq!(span(v(12, 0)), (v(12, 0), v(1, 1)), "{name}: DEL");
        assert_eq!(span(v(12, 1)), (v(12, 1), v(1, 2)), "{name}: OK");
        let alt = if name == "ja" {
            (v(12, 3), v(1, 1))
        } else {
            (v(11, 3), v(2, 1))
        };
        assert_eq!(span(v(12, 3)), alt, "{name}: ALT GR");
        assert_eq!(label_at(&popup, v(12, 3)), ICON_ALT);
        assert_eq!(popup.keys.len(), if name == "ja" { 55 } else { 54 });
    }
}

#[test]
fn every_key_is_reachable() {
    let (_lock, cfg, log) = setup();
    let moves = [SDLK_UP, SDLK_DOWN, SDLK_LEFT, SDLK_RIGHT];
    for (name, layout) in LAYOUTS {
        let popup = push(GuiTextEditPopupKeyboard::with_layout(
            "t",
            "",
            callback(&log),
            false,
            layout,
        ));
        let (keyboard, home): (ComponentRef, ComponentRef) = {
            let p = popup.borrow();
            (p.keyboard_grid.clone(), p.keys[0].button.clone())
        };
        let on_keyboard = || {
            let p = popup.borrow();
            p.grid
                .borrow()
                .get_selected_component()
                .is_some_and(|c| Rc::ptr_eq(&c, &keyboard))
        };

        // breadth-first over the cursor cells, each reached from the first
        // key by the moves of its path
        let mut seen = vec![Vec2i::new(0, 0)];
        let mut paths = std::collections::VecDeque::from([Vec::new()]);
        while let Some(path) = paths.pop_front() {
            for dir in moves {
                popup.borrow().grid.borrow_mut().set_cursor_to(&keyboard);
                popup
                    .borrow()
                    .keyboard_grid
                    .borrow_mut()
                    .set_cursor_to(&home);
                for &k in path.iter().chain([&dir]) {
                    press(&cfg, k);
                }
                if !on_keyboard() {
                    continue;
                }
                let cell = popup.borrow().keyboard_cursor();
                if !seen.contains(&cell) {
                    seen.push(cell);
                    let mut next = path.clone();
                    next.push(dir);
                    paths.push_back(next);
                }
            }
        }

        let p = popup.borrow();
        for (i, key) in p.keys.iter().enumerate() {
            assert!(
                seen.iter().any(|&c| p.key_at(c) == Some(i)),
                "{name}: key at {:?} unreachable",
                key.pos
            );
        }
        drop(p);
        clear_stack();
    }
}

#[test]
fn every_key_types_its_label_on_every_layer() {
    let (_lock, _cfg, log) = setup();
    for (name, layout) in LAYOUTS {
        let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, layout);
        let state = &popup.state;
        for key in &popup.keys {
            let any = key.button.borrow();
            let button = any.as_any().downcast_ref::<KeyButton>().unwrap();
            let KeyKind::Key(labels) = &button.kind else {
                continue;
            };
            if [ICON_DEL, ICON_OK, " ", "RESET", "CANCEL"].contains(&labels[0].as_str()) {
                continue;
            }
            for layer in 0..BUTTON_LAYER_SIZE {
                state.alt.set(layer >= 2);
                state.shift.set(layer % 2 == 1);
                state.text.borrow_mut().set_value("");
                state.text.borrow_mut().set_cursor(0);
                button.press();
                let typed = state.text.borrow().get_value();
                // the mark key types nothing after nothing; an empty ALT GR
                // key types nothing
                let expected = if labels[layer] == KANA_MARK || (layer >= 2 && labels[2].is_empty())
                {
                    ""
                } else {
                    labels[layer].as_str()
                };
                assert_eq!(typed, expected, "{name} {:?} layer {layer}", key.pos);
            }
        }
        state.alt.set(false);
        state.shift.set(false);
    }
}

#[test]
fn german_spanish_italian_and_portuguese_keys() {
    let (_lock, _cfg, log) = setup();
    let labels = |layout: &'static Layout, cell: Vec2i| {
        let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, layout);
        let key = &popup.keys[popup.key_at(cell).unwrap()];
        let any = key.button.borrow();
        let KeyKind::Key(labels) = &any.as_any().downcast_ref::<KeyButton>().unwrap().kind else {
            panic!("not a typing key");
        };
        labels.clone()
    };
    let v = Vec2i::new;
    // German QWERTZ: z and y swapped, ß, umlauts
    assert_eq!(labels(&KB_DE, v(5, 1))[..2], ["z", "Z"]);
    assert_eq!(labels(&KB_DE, v(1, 3))[..2], ["y", "Y"]);
    assert_eq!(labels(&KB_DE, v(10, 0))[0], "ß");
    assert_eq!(labels(&KB_DE, v(10, 1))[..2], ["ü", "Ü"]);
    assert_eq!(labels(&KB_DE, v(9, 2))[..2], ["ö", "Ö"]);
    assert_eq!(labels(&KB_DE, v(10, 2))[..2], ["ä", "Ä"]);
    assert_eq!(labels(&KB_DE, v(0, 1))[2], "@");
    // Spanish: ñ, ¡ ¿, accents on ALT GR
    assert_eq!(labels(&KB_ES, v(9, 2))[..2], ["ñ", "Ñ"]);
    assert_eq!(labels(&KB_ES, v(11, 0))[..2], ["¡", "¿"]);
    assert_eq!(labels(&KB_ES, v(0, 1))[2..], ["á", "Á"]);
    assert_eq!(labels(&KB_ES, v(1, 1))[2..], ["é", "É"]);
    // Italian: à è é ì ò ù on their keys
    assert_eq!(labels(&KB_IT, v(10, 1))[..2], ["è", "é"]);
    assert_eq!(labels(&KB_IT, v(11, 0))[0], "ì");
    assert_eq!(labels(&KB_IT, v(9, 2))[0], "ò");
    assert_eq!(labels(&KB_IT, v(10, 2))[0], "à");
    assert_eq!(labels(&KB_IT, v(11, 2))[0], "ù");
    // Portuguese: ç and º in Portugal, ç ~ in Brazil (ABNT2), ã õ
    assert_eq!(labels(&KB_PT, v(9, 2))[..2], ["ç", "Ç"]);
    assert_eq!(labels(&KB_PT, v(10, 2))[..2], ["º", "ª"]);
    assert_eq!(labels(&KB_PT_BR, v(9, 2))[..2], ["ç", "Ç"]);
    assert_eq!(labels(&KB_PT_BR, v(10, 2))[..2], ["~", "^"]);
    assert_eq!(labels(&KB_PT_BR, v(1, 0))[1], "@");
    assert_eq!(labels(&KB_PT, v(3, 1))[2..], ["ã", "Ã"]);
    assert_eq!(labels(&KB_PT_BR, v(9, 1))[2..], ["õ", "Õ"]);
}

#[test]
fn japanese_mark_key_cycles_kana() {
    let (_lock, _cfg, log) = setup();
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_JA);
    let text = popup.text().clone();
    let typed = |keys: &[&str]| {
        text.borrow_mut().set_value("");
        text.borrow_mut().set_cursor(0);
        for k in keys {
            type_text(&text, k);
        }
        text.borrow().get_value()
    };
    let m = KANA_MARK;

    // voiced (dakuten)
    assert_eq!(typed(&["か", m]), "が");
    assert_eq!(typed(&["か", m, m]), "か");
    assert_eq!(typed(&["さ", m]), "ざ");
    assert_eq!(typed(&["ち", m]), "ぢ");
    // voiced, then semi-voiced (handakuten), then plain
    assert_eq!(typed(&["は", m]), "ば");
    assert_eq!(typed(&["は", m, m]), "ぱ");
    assert_eq!(typed(&["は", m, m, m]), "は");
    assert_eq!(typed(&["ほ", m, m]), "ぽ");
    // small first, then voiced
    assert_eq!(typed(&["つ", m]), "っ");
    assert_eq!(typed(&["つ", m, m]), "づ");
    assert_eq!(typed(&["つ", m, m, m]), "つ");
    assert_eq!(typed(&["う", m, m]), "ゔ");
    assert_eq!(typed(&["や", m]), "ゃ");
    assert_eq!(typed(&["や", m, m]), "や");
    assert_eq!(typed(&["あ", m]), "ぁ");
    assert_eq!(typed(&["わ", m]), "ゎ");
    // katakana
    assert_eq!(typed(&["カ", m]), "ガ");
    assert_eq!(typed(&["ハ", m, m]), "パ");
    assert_eq!(typed(&["ウ", m]), "ゥ");
    assert_eq!(typed(&["ウ", m, m]), "ヴ");
    assert_eq!(typed(&["ツ", m]), "ッ");
    assert_eq!(typed(&["ヨ", m]), "ョ");
    // only the kana before the cursor changes
    assert_eq!(typed(&["は", "か", m]), "はが");
    assert_eq!(typed(&["ス", "ー", "ハ", m, m, "ー"]), "スーパー");
    // nothing to change: nothing typed
    assert_eq!(typed(&[m]), "");
    assert_eq!(typed(&["ん", m]), "ん");
    assert_eq!(typed(&["ー", m]), "ー");
    assert_eq!(typed(&["a", m]), "a");
    assert_eq!(typed(&["な", m]), "な");
    // the cursor stays after the changed kana
    text.borrow_mut().set_value("かき");
    text.borrow_mut().set_cursor("か".len());
    type_text(&text, m);
    assert_eq!(text.borrow().get_value(), "がき");
    assert_eq!(text.borrow().cursor(), "が".len());
}

#[test]
fn japanese_keyboard_types_kana() {
    let (_lock, cfg, log) = setup();
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "t",
        "",
        callback(&log),
        false,
        &KB_JA,
    ));
    let cursor = || popup.borrow().keyboard_cursor();
    let label = |cell: Vec2i| label_at(&popup.borrow(), cell);

    // は (row 2, column 5), then the mark key (row 0, column 11)
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_DOWN);
    for _ in 0..5 {
        press(&cfg, SDLK_RIGHT);
    }
    assert_eq!(label(cursor()), "は");
    press(&cfg, SDLK_RETURN);
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_UP);
    for _ in 0..6 {
        press(&cfg, SDLK_RIGHT);
    }
    assert_eq!(cursor(), Vec2i::new(11, 0));
    assert_eq!(label(cursor()), KANA_MARK);
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ば");

    // Y: katakana, which stays on (unlike Korean's SHIFT)
    press(&cfg, SDLK_y);
    assert_eq!(label(Vec2i::new(0, 0)), "ア");
    press(&cfg, SDLK_DOWN); // ー
    press(&cfg, SDLK_RETURN);
    press(&cfg, SDLK_LEFT); // ユ
    press(&cfg, SDLK_RETURN);
    assert_eq!(value(&popup), "ばーユ");
    assert!(popup.borrow().is_shifted());
    press(&cfg, SDLK_UP);
    press(&cfg, SDLK_RIGHT);
    press(&cfg, SDLK_RETURN); // the mark key: small ユ
    assert_eq!(value(&popup), "ばーュ");

    // ALT GR (one column, the last of the fourth row): Latin and digits
    for _ in 0..3 {
        press(&cfg, SDLK_DOWN);
    }
    press(&cfg, SDLK_RIGHT);
    assert_eq!(cursor(), Vec2i::new(12, 3));
    assert_eq!(label(cursor()), ICON_ALT);
    press(&cfg, SDLK_RETURN);
    assert!(popup.borrow().is_alted() && !popup.borrow().is_shifted());
    assert_eq!(label(Vec2i::new(0, 0)), "1");
    assert_eq!(label(Vec2i::new(10, 0)), "、");
    assert_eq!(label(Vec2i::new(0, 3)), "z");
    press(&cfg, SDLK_y);
    assert_eq!(label(Vec2i::new(0, 3)), "Z");
    clear_stack();
}

/// The glyph index of each character of `text` in a font file's bytes (0:
/// missing), straight from FreeType.
fn glyph_indices(font: &[u8], text: &str) -> Vec<(char, u32)> {
    use freetype_sys as ft;
    let mut library: ft::FT_Library = std::ptr::null_mut();
    let mut face: ft::FT_Face = std::ptr::null_mut();
    // SAFETY: valid out pointers; `font` outlives the face, which is
    // released before returning, then the library.
    unsafe {
        assert_eq!(ft::FT_Init_FreeType(&raw mut library), 0);
        assert_eq!(
            ft::FT_New_Memory_Face(
                library,
                font.as_ptr(),
                font.len() as ft::FT_Long,
                0,
                &raw mut face
            ),
            0
        );
        let indices = text
            .chars()
            .map(|c| (c, ft::FT_Get_Char_Index(face, ft::FT_ULong::from(c)) as u32))
            .collect();
        ft::FT_Done_Face(face);
        ft::FT_Done_FreeType(library);
        indices
    }
}

#[test]
fn every_label_has_a_glyph() {
    use crate::core::resources::resource_manager;
    let _lock = crate::core::test_lock::lock();
    // the Latin characters are in the bundled font; Hangul and kana only in
    // the CJK fallback font (`DroidSansFallbackFull.ttf`, see
    // `core::resources::font`), checked when installed
    let bundled = resource_manager::get_file_data(Font::get_default_path());
    let cjk = std::fs::read("/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf").ok();

    let mut latin = String::new();
    let mut east_asian = String::new();
    for (_, layout) in LAYOUTS {
        for k in layout.iter().flatten().filter(|k| !is_special(k)) {
            for c in k.chars() {
                if u32::from(c) >= 0x3000 {
                    east_asian.push(c);
                } else {
                    latin.push(c);
                }
            }
        }
    }
    // and what the mark key makes
    let kana = ('\u{3041}'..='\u{3094}').chain('\u{30A1}'..='\u{30F4}');
    east_asian.extend(kana.filter_map(kana::cycle));

    let missing = |font: &[u8], text: &str| -> Vec<char> {
        glyph_indices(font, text)
            .into_iter()
            .filter(|&(_, i)| i == 0)
            .map(|(c, _)| c)
            .collect()
    };
    assert_eq!(missing(bundled.as_slice(), &latin), [], "bundled font");
    match cjk {
        Some(cjk) => assert_eq!(missing(&cjk, &east_asian), [], "CJK font"),
        None => crate::test_support::skip(
            "cjk",
            "no DroidSansFallbackFull.ttf (Debian package fonts-droid-fallback): CJK labels not checked",
        ),
    }
}

#[test]
fn invert_buttons_swaps_the_confirm_and_cancel_buttons() {
    let (_lock, cfg, log) = setup();
    crate::core::settings::set_bool(crate::core::input_config::INVERT_BUTTONS, true);
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "",
        callback(&log),
        false,
        &KB_US,
    ));
    let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    press(&cfg, SDLK_DOWN);
    let prompts = popup.borrow_mut().get_help_prompts();
    assert_eq!(prompts[0], p("b", "1"));
    assert!(prompts.contains(&p("a", "BACK")));
    // "b" (Backspace here) presses the key, "a" (Return) closes
    press(&cfg, BACKSPACE);
    assert_eq!(value(&popup), "1");
    press(&cfg, SDLK_RETURN);
    assert_eq!(window::get_gui_stack_size(), 0);
    assert!(log.borrow().is_empty());
}

/// Degauss: the keyboard's X (accept) and Y (shift) are the buttons
/// themselves, not swapped by `InvertXYButtons`; the help shows them.
#[test]
fn x_and_y_ignore_the_x_y_swap() {
    let (_lock, cfg, log) = setup();
    crate::core::settings::set_bool(crate::core::input_config::INVERT_XY_BUTTONS, true);
    let popup = push(GuiTextEditPopupKeyboard::with_layout(
        "name",
        "",
        callback(&log),
        false,
        &KB_US,
    ));
    let icons: Vec<(String, String)> = popup
        .borrow_mut()
        .get_help_prompts()
        .into_iter()
        .map(|(name, action)| {
            (
                crate::core::input_config::help_icon_name(&name).to_owned(),
                action,
            )
        })
        .collect();
    assert!(icons.contains(&("x".to_owned(), "RESET".to_owned())));
    assert!(icons.contains(&("y".to_owned(), "SHIFT".to_owned())));
    // Y shifts: the first key of the second row types its shifted label
    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_y);
    assert_eq!(popup.borrow_mut().get_help_prompts()[0].1, "!");
    assert_eq!(window::get_gui_stack_size(), 1);
    // X accepts
    press(&cfg, SDLK_x);
    assert_eq!(*log.borrow(), ["ok \"\" stack=1"]);
    assert_eq!(window::get_gui_stack_size(), 0);
    crate::core::settings::set_bool(crate::core::input_config::INVERT_XY_BUTTONS, false);
}
