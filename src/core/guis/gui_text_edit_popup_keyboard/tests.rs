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
    assert!(std::ptr::eq(layout_for_language(""), &KB_US));
    assert!(std::ptr::eq(layout_for_language("en_US"), &KB_US));
    assert!(std::ptr::eq(layout_for_language("fr_FR"), &KB_FR));
    assert!(std::ptr::eq(layout_for_language("FR_ca"), &KB_FR));
    assert!(std::ptr::eq(layout_for_language("fr"), &KB_FR));
    assert!(std::ptr::eq(layout_for_language("ko_KR"), &KB_KR));
    assert!(std::ptr::eq(layout_for_language("de_DE"), &KB_US));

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

    // small screens: full screen
    renderer::set_screen_size(320, 240);
    let popup = GuiTextEditPopupKeyboard::with_layout("t", "", callback(&log), false, &KB_US);
    assert_eq!(popup.get_size(), Vec2::new(320.0, 240.0));
    assert_eq!(popup.get_position(), Vec3::ZERO);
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
        (b.box_look, b.cache_label.clone())
    };
    window::render();
    rec.frame();
    assert_eq!(
        look(Vec2i::new(0, 0)),
        ((":/button.png", KEY_BOX_COLOR), "1".to_owned())
    );

    press(&cfg, SDLK_DOWN);
    press(&cfg, SDLK_y);
    window::render();
    rec.frame();
    assert_eq!(
        look(Vec2i::new(0, 0)),
        (
            (":/button_filled.png", KEY_BOX_COLOR_FOCUSED),
            "!".to_owned()
        )
    );
    assert_eq!(
        look(Vec2i::new(0, 4)).0,
        (":/button_filled.png", KEY_BOX_COLOR_TOGGLED)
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
fn the_factory_builds_the_keyboard() {
    let (_lock, cfg, log) = setup();
    assert!(!gui_text_edit_popup::uses_keyboard());
    gui_text_edit_popup::set_use_keyboard(true);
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
}
