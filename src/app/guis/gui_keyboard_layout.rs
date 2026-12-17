//! Batocera's key picker (`es-app/src/guis/GuiKeyboardLayout.{h,cpp}`),
//! re-implemented from its behavior for the pad-to-keyboard editor of a
//! Batocera installation (not in RetroPie ES).
//!
//! A picture of a PC keyboard (Batocera's `kblayout.svg`, found in the
//! resources of a Batocera installation: the picker exists only where
//! that file does) over the screen; the arrows move the cursor key by key
//! (a key wider than one cell is skipped as one), X adds the key to a
//! combination, A (or START) picks the keys, Y picks none (clears the
//! action), back closes. The keys the action sends are shown red, those
//! of the combination being built blue, the cursor light blue: each move
//! recolors the keys in the SVG text and rasterizes it again.
//!
//! Lean difference with Batocera, which writes the recolored SVG to
//! `/tmp/kblayout-1.svg` / `-2.svg` on each move (two names, to defeat its
//! texture cache) and loads it back: the SVG is rasterized from memory
//! straight at the size it is drawn, with no file written.
//!
//! Cost: nothing until the editor opens it; then the SVG (about 210 KB)
//! held as text and one raster of the drawn size (about 1.5 MB at
//! 1280x720), rasterized again on each move.

use std::collections::BTreeSet;
use std::rc::Rc;

use crate::core::components::image_component::ImageComponent;
use crate::core::gui_component::{self, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig, button_back, button_ok, unswapped_prompt};
use crate::core::locale::n_;
use crate::core::renderer;
use crate::core::resources::resource_manager;
use crate::core::resources::texture_data;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::window;

/// The keyboard picture, a resource of a Batocera installation.
const KB_LAYOUT: &str = ":/kblayout.svg";

/// `KB_WIDTH`: the share of the screen the picture may take.
const KB_WIDTH: f32 = 0.92;

/// `kbLayout`: the key under each cell of the picture, row by row (`""`:
/// no key; a wide key fills several cells).
pub const KB_LAYOUT_CELLS: &[&[&str]] = &[
    &[
        "KEY_ESC",
        "",
        "KEY_F1",
        "KEY_F2",
        "KEY_F3",
        "KEY_F4",
        "KEY_F5",
        "KEY_F6",
        "KEY_F7",
        "KEY_F8",
        "KEY_F9",
        "KEY_F10",
        "KEY_F11",
        "KEY_F12",
        "KEY_PRINT",
        "KEY_SCROLLLOCK",
        "KEY_PAUSE",
        "KEY_NONE",
    ],
    &[
        "KEY_GRAVE",
        "KEY_1",
        "KEY_2",
        "KEY_3",
        "KEY_4",
        "KEY_5",
        "KEY_6",
        "KEY_7",
        "KEY_8",
        "KEY_9",
        "KEY_0",
        "KEY_MINUS",
        "KEY_EQUAL",
        "KEY_BACKSPACE",
        "KEY_INSERT",
        "KEY_HOME",
        "KEY_PAGEUP",
        "KEY_NUMLOCK",
        "KEY_KPSLASH",
        "KEY_KPASTERISK",
        "KEY_KPMINUS",
    ],
    &[
        "KEY_TAB",
        "KEY_Q",
        "KEY_W",
        "KEY_E",
        "KEY_R",
        "KEY_T",
        "KEY_Y",
        "KEY_U",
        "KEY_I",
        "KEY_O",
        "KEY_P",
        "KEY_LEFTBRACE",
        "KEY_RIGHTBRACE",
        "KEY_BACKSLASH",
        "KEY_DELETE",
        "KEY_END",
        "KEY_PAGEDOWN",
        "KEY_KP7",
        "KEY_KP8",
        "KEY_KP9",
        "KEY_KPPLUS",
    ],
    &[
        "KEY_CAPSLOCK",
        "KEY_A",
        "KEY_S",
        "KEY_D",
        "KEY_F",
        "KEY_G",
        "KEY_H",
        "KEY_J",
        "KEY_K",
        "KEY_L",
        "KEY_SEMICOLON",
        "KEY_APOSTROPHE",
        "KEY_ENTER",
        "KEY_ENTER",
        "",
        "",
        "",
        "KEY_KP4",
        "KEY_KP5",
        "KEY_KP6",
        "KEY_KPPLUS",
        "BTN_LEFT",
        "BTN_MIDDLE",
        "BTN_RIGHT",
    ],
    &[
        "KEY_LEFTSHIFT",
        "KEY_Z",
        "KEY_X",
        "KEY_C",
        "KEY_V",
        "KEY_B",
        "KEY_N",
        "KEY_M",
        "KEY_COMMA",
        "KEY_DOT",
        "KEY_SLASH",
        "KEY_RIGHTSHIFT",
        "KEY_RIGHTSHIFT",
        "KEY_RIGHTSHIFT",
        "",
        "KEY_UP",
        "",
        "KEY_KP1",
        "KEY_KP2",
        "KEY_KP3",
        "KEY_KPENTER",
        "BTN_LEFT",
        "BTN_MIDDLE",
        "BTN_RIGHT",
    ],
    &[
        "KEY_LEFTCTRL",
        "KEY_LEFTMETA",
        "KEY_LEFTALT",
        "KEY_SPACE",
        "KEY_SPACE",
        "KEY_SPACE",
        "KEY_SPACE",
        "KEY_SPACE",
        "KEY_SPACE",
        "KEY_RIGHTALT",
        "KEY_RIGHTMETA",
        "KEY_MENU",
        "KEY_RIGHTCTRL",
        "KEY_RIGHTCTRL",
        "KEY_LEFT",
        "KEY_DOWN",
        "KEY_RIGHT",
        "KEY_KP0",
        "KEY_KP0",
        "KEY_KPDOT",
        "KEY_KPENTER",
        "BTN_LEFT",
        "BTN_MIDDLE",
        "BTN_RIGHT",
    ],
];

/// What the picker hands back: the keys picked (none to clear).
pub type OkCallback = Rc<dyn Fn(&BTreeSet<String>)>;

/// `isEnabled`: the keyboard picture exists.
pub fn is_enabled() -> bool {
    resource_manager::file_exists(KB_LAYOUT)
}

/// Where the cursor starts: on the first key the action sends, else on
/// ENTER (its first cell, in the last row holding it, as Batocera's
/// search).
fn start_cell(active_keys: &BTreeSet<String>) -> (usize, usize) {
    let sel = active_keys
        .iter()
        .next()
        .map_or("KEY_ENTER", String::as_str);
    let mut pos = (0, 0);
    for (y, row) in KB_LAYOUT_CELLS.iter().enumerate() {
        if let Some(x) = row.iter().position(|k| *k == sel) {
            pos = (x, y);
        }
    }
    pos
}

/// The direction of a cursor move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
}

/// The cell the cursor goes to from `(x, y)` (Batocera's moves: the cells
/// of the same key and the empty ones are skipped, the rows and columns
/// wrap around).
pub fn move_cursor(x: usize, y: usize, dir: Move) -> (usize, usize) {
    let layout = KB_LAYOUT_CELLS;
    let current = layout[y][x];
    let skip = |k: &str| k.is_empty() || k == current;
    let (mut x, mut y) = (x as isize, y as isize);
    let at = |x: isize, y: isize| layout[y as usize][x as usize];
    match dir {
        Move::Left => {
            let len = layout[y as usize].len() as isize;
            x = if x == 0 { len - 1 } else { x - 1 };
            while x > 0 && skip(at(x, y)) {
                x -= 1;
            }
        }
        Move::Right => {
            let len = layout[y as usize].len() as isize;
            x = if x + 1 >= len { 0 } else { x + 1 };
            while x + 1 < len && skip(at(x, y)) {
                x += 1;
            }
            if x + 1 == len && skip(at(x, y)) {
                x = 0;
            }
        }
        Move::Down => {
            y += 1;
            while (y as usize) < layout.len()
                && (x as usize) < layout[y as usize].len()
                && skip(at(x, y))
            {
                y += 1;
            }
            if y as usize >= layout.len() {
                y = 0;
            }
            let len = layout[y as usize].len() as isize;
            if x >= len {
                x = len - 1;
            }
            while x > 0 && at(x, y).is_empty() {
                x -= 1;
            }
        }
        Move::Up => {
            y -= 1;
            while y > 0 && (x as usize) < layout[y as usize].len() && skip(at(x, y)) {
                y -= 1;
            }
            if y < 0 {
                y = layout.len() as isize - 1;
            }
            let len = layout[y as usize].len() as isize;
            if x >= len {
                x = len - 1;
            }
            while x > 0 && at(x, y).is_empty() {
                x -= 1;
            }
        }
    }
    (x as usize, y as usize)
}

/// The `<rect .../>` elements of `svg` (`extractStrings(svg, "<rect",
/// "/>")`: the text between the two).
fn rects(svg: &str) -> Vec<String> {
    let mut ret = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<rect") {
        let after = &rest[start + 5..];
        let Some(end) = after.find("/>") else {
            break;
        };
        ret.push(after[..end].to_owned());
        rest = &after[end + 2..];
    }
    ret
}

/// Recolors in `svg` the keys of `keys` (their rectangles' gray fill).
fn recolor(svg: &mut String, keys: &BTreeSet<String>, color: &str) {
    for rect in rects(svg) {
        if keys.iter().any(|k| rect.contains(&format!("\"{k}\""))) {
            let resp = rect.replace("fill:#808080", color);
            *svg = svg.replace(&rect, &resp);
        }
    }
}

/// `selectKey(keyName)`'s SVG text: the keys of the action (red), or of
/// the combination being built (blue), the cursor's key (light blue), the
/// background and keys darker, then the styles Batocera trims.
pub fn colored_svg(
    source: &str,
    key_name: &str,
    active_keys: &BTreeSet<String>,
    selected_keys: &BTreeSet<String>,
) -> String {
    let mut svg = source.to_owned();

    if !selected_keys.is_empty() {
        // Set selected key red
        recolor(&mut svg, selected_keys, "fill:#395DAE");
    } else {
        // Set active key red
        recolor(&mut svg, active_keys, "fill:#AB4F6F");
    }

    // Set selected key blue
    for rect in rects(&svg) {
        if rect.contains(&format!("\"{key_name}\"")) {
            let resp = rect
                .replace("fill:#808080", "fill:#597DCE")
                .replace("fill:#395DAE", "fill:#698DDE")
                .replace("fill:#AB4F6F", "fill:#698DDE");
            svg = svg.replace(&rect, &resp);
        }
    }

    svg = svg
        .replace("fill:#333333", "fill:#242424")
        .replace("fill:#808080", "fill:#404040");

    // Optimize required size
    for style in [
        ";fill-opacity:1;fill-rule:nonzero;stroke:none",
        ";stroke-linejoin:round;stroke-miterlimit:4;stroke-dasharray:none;stroke-dashoffset:0;stroke-opacity:1;paint-order:stroke markers fill",
        ";stroke-width:3.6312573",
        ";stroke-width:4.4454608",
        ";stroke-width:5.34725142",
        ";stroke-width:5.31482887",
        ";stroke-width:5.14240026",
        "inkscape:connector-curvature=\"0\"",
    ] {
        svg = svg.replace(style, "");
    }
    svg
}

/// Batocera's `GuiKeyboardLayout`.
pub struct GuiKeyboardLayout {
    base: GuiComponentBase,
    keyboard: ComponentRef,
    keyboard_svg: String,
    active_keys: BTreeSet<String>,
    selected_keys: BTreeSet<String>,
    x: usize,
    y: usize,
    ok_callback: Option<OkCallback>,
}

impl GuiKeyboardLayout {
    /// `GuiKeyboardLayout(window, okCallback, activeKeys)`.
    pub fn new(ok_callback: Option<OkCallback>, active_keys: Option<&BTreeSet<String>>) -> Self {
        let active_keys = active_keys.cloned().unwrap_or_default();
        let (x, y) = start_cell(&active_keys);

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let keyboard = gui_component::make(ImageComponent::new_ex(true, false));
        {
            let mut k = keyboard.borrow_mut();
            k.set_origin(0.5, 0.5);
            k.set_position(sw / 2.0, sh / 2.0, 0.0);
        }

        let mut base = GuiComponentBase::new();
        base.add_child(keyboard.clone());

        let data = resource_manager::get_file_data(KB_LAYOUT);
        let keyboard_svg = String::from_utf8_lossy(data.as_slice()).into_owned();

        let mut gui = Self {
            base,
            keyboard,
            keyboard_svg,
            active_keys,
            selected_keys: BTreeSet::new(),
            x,
            y,
            ok_callback,
        };
        gui.set_size(sw, sh);
        let key = KB_LAYOUT_CELLS[y][x];
        gui.select_key(key);
        gui
    }

    /// The cursor's key.
    pub fn current_key(&self) -> &'static str {
        KB_LAYOUT_CELLS[self.y][self.x]
    }

    /// `selectKey`: the picture with the cursor on `key_name`, rasterized
    /// at the size it is drawn (`setMaxSize(KB_WIDTH x the screen)`).
    fn select_key(&mut self, key_name: &str) {
        let svg = colored_svg(
            &self.keyboard_svg,
            key_name,
            &self.active_keys,
            &self.selected_keys,
        );

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        // the height the picture is drawn at once fitted in the box
        let probe = texture_data::rasterize_svg(svg.as_bytes(), 1.0);
        let Some((w, h)) = probe.map(|p| (p.source_width, p.source_height)) else {
            log::error!("GuiKeyboardLayout: cannot read {KB_LAYOUT}");
            return;
        };
        let (max_w, max_h) = (sw * KB_WIDTH, sh * KB_WIDTH);
        let height = (max_h).min(max_w * h / w).round().max(1.0);
        let Some(raster) = texture_data::rasterize_svg(svg.as_bytes(), height) else {
            return;
        };

        let texture = TextureResource::get("", false, false, true, true);
        texture.init_from_pixels(&raster.pixels, raster.width, raster.height);
        let mut k = self.keyboard.borrow_mut();
        let Some(image) = k.as_any_mut().downcast_mut::<ImageComponent>() else {
            return;
        };
        image.set_image_texture(Some(texture));
        image.set_max_size(max_w, max_h);
    }

    fn close(&self) {
        window::remove_gui(self.id());
    }
}

impl GuiComponent for GuiKeyboardLayout {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0
            && (config.is_mapped_to(button_ok(), input) || config.is_mapped_to("start", input))
        {
            if let Some(callback) = &self.ok_callback {
                let mut set = self.selected_keys.clone();
                set.insert(self.current_key().to_owned());
                if self.current_key() == "KEY_NONE" {
                    set.clear();
                }
                let callback = callback.clone();
                // the editor rebuilds its list: after this event
                window::defer(move || callback(&set));
            }
            self.close();
            return true;
        }

        // Degauss: the keyboard's X and Y are the buttons themselves, not
        // swapped by `InvertXYButtons` (A and B follow `InvertButtons`)
        if input.value != 0 && config.is_mapped_to("x", input) {
            let curr_cell = self.current_key().to_owned();
            if !self.selected_keys.remove(&curr_cell) {
                self.selected_keys.insert(curr_cell.clone());
            }
            self.select_key(&curr_cell);
            return true;
        }

        if input.value != 0 && config.is_mapped_to("y", input) {
            if let Some(callback) = &self.ok_callback {
                let callback = callback.clone();
                window::defer(move || callback(&BTreeSet::new()));
            }
            self.close();
            return true;
        }

        if input.value != 0 && config.is_mapped_to(button_back(), input) {
            self.close();
            return true;
        }

        if input.value == 0 {
            return false;
        }
        let dir = if config.is_mapped_like("left", input) {
            Move::Left
        } else if config.is_mapped_like("right", input) {
            Move::Right
        } else if config.is_mapped_like("down", input) {
            Move::Down
        } else if config.is_mapped_like("up", input) {
            Move::Up
        } else {
            return false;
        };
        let (x, y) = move_cursor(self.x, self.y, dir);
        if (x, y) != (self.x, self.y) {
            self.x = x;
            self.y = y;
            let key = self.current_key();
            self.select_key(key);
        }
        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![
            (button_back().to_owned(), n_("BACK").to_owned()),
            (button_ok().to_owned(), n_("OK").to_owned()),
            (unswapped_prompt("y").to_owned(), n_("RESET").to_owned()),
            (
                unswapped_prompt("x").to_owned(),
                n_("ADD COMBINATION KEY").to_owned(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_cursor_starts_on_the_action_key() {
        assert_eq!(start_cell(&BTreeSet::new()), (12, 3));
        assert_eq!(start_cell(&keys(&["KEY_Q"])), (1, 2));
        assert_eq!(start_cell(&keys(&["KEY_NOPE"])), (0, 0));
    }

    #[test]
    fn moves_skip_wide_keys_and_gaps() {
        // ESC, then the gap, then F1
        assert_eq!(move_cursor(0, 0, Move::Right), (2, 0));
        assert_eq!(move_cursor(2, 0, Move::Left), (0, 0));
        // wraps around
        assert_eq!(move_cursor(0, 0, Move::Left), (17, 0));
        assert_eq!(move_cursor(17, 0, Move::Right), (0, 0));
        // space is one key
        assert_eq!(move_cursor(3, 5, Move::Right), (9, 5));
        assert_eq!(move_cursor(8, 5, Move::Left), (2, 5));
        // down from A to Z, from Z to the space bar
        assert_eq!(move_cursor(1, 3, Move::Down), (1, 4));
        assert_eq!(move_cursor(3, 4, Move::Down), (3, 5));
        // from the bottom row to the top one
        assert_eq!(move_cursor(0, 5, Move::Down), (0, 0));
        // up from the space bar
        assert_eq!(move_cursor(5, 5, Move::Up), (5, 4));
        // the mouse buttons have no cell above: the closest key
        assert_eq!(move_cursor(22, 3, Move::Up), (20, 2));
    }

    /// Degauss: the picker's X and Y are the buttons themselves, the X/Y
    /// swap left to the other screens; its help shows those buttons.
    #[test]
    fn x_and_y_ignore_the_x_y_swap() {
        use crate::core::input_config::{INVERT_XY_BUTTONS, InputType, help_icon_name};
        use crate::core::settings;
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        settings::set_bool(INVERT_XY_BUTTONS, true);
        let cfg = InputConfig::new(0, "Pad", "guid");
        let button = |id, value| Input::new(0, InputType::Button, id, value, true);
        cfg.map_input("x", button(2, 1));
        cfg.map_input("y", button(3, 1));
        let picked = Rc::new(std::cell::RefCell::new(None));
        let log = picked.clone();
        let callback: OkCallback = Rc::new(move |keys: &BTreeSet<String>| {
            *log.borrow_mut() = Some(keys.clone());
        });
        let mut gui = GuiKeyboardLayout::new(Some(callback), None);
        // the X button adds the key under the cursor
        assert!(gui.input(&cfg, button(2, 1)));
        assert_eq!(gui.selected_keys, keys(&["KEY_ENTER"]));
        // the Y button clears the action
        assert!(gui.input(&cfg, button(3, 1)));
        window::flush_deferred();
        assert_eq!(*picked.borrow(), Some(BTreeSet::new()));
        let prompts = gui.get_help_prompts();
        let icons: Vec<(&str, &str)> = prompts
            .iter()
            .map(|(name, action)| (help_icon_name(name), action.as_str()))
            .collect();
        assert_eq!(icons[2], ("y", "RESET"));
        assert_eq!(icons[3], ("x", "ADD COMBINATION KEY"));
        settings::set_bool(INVERT_XY_BUTTONS, false);
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
    }

    #[test]
    fn keys_are_recolored() {
        let svg = r#"<svg><rect id="KEY_A" style="fill:#808080;fill-opacity:1;fill-rule:nonzero;stroke:none"/><rect id="KEY_B" style="fill:#808080"/><rect id="KEY_C" style="fill:#808080"/><path style="fill:#333333"/></svg>"#;
        let out = colored_svg(svg, "KEY_C", &keys(&["KEY_A"]), &BTreeSet::new());
        assert_eq!(
            out,
            r#"<svg><rect id="KEY_A" style="fill:#AB4F6F"/><rect id="KEY_B" style="fill:#404040"/><rect id="KEY_C" style="fill:#597DCE"/><path style="fill:#242424"/></svg>"#
        );
        // a combination being built hides the action's keys
        let out = colored_svg(svg, "KEY_A", &keys(&["KEY_A"]), &keys(&["KEY_A", "KEY_B"]));
        assert!(out.contains(r#"id="KEY_A" style="fill:#698DDE"#));
        assert!(out.contains(r#"id="KEY_B" style="fill:#395DAE""#));
    }
}
