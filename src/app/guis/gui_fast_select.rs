//! Port of `es-app/src/guis/GuiFastSelect.{h,cpp}`: hold select, pick a
//! letter (up/down) and a sort (left/right), release select to apply them
//! to the gamelist. Nothing in ES at this commit opens it; it is ported
//! for completeness.
//!
//! Batocera's sorts (F1) are offered, with their icons, and the sort
//! applied is remembered for the system (F2), as in the options menu.
//!
//! ES keeps an `IGameListView*`; here the shared view. The constructor and
//! the select release borrow it, so neither may run while the view is
//! borrowed (the view opening it would defer the push).

use std::cell::RefCell;
use std::ffi::c_char;
use std::rc::Rc;

use crate::app::file_data::FileChangeType;
use crate::app::file_sorts::{self, Comparator};
use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::settings;
use crate::core::theme_data::theme_flags::{COLOR, FONT_PATH, PATH};
use crate::core::window;

/// What this GUI calls on `CollectionSystemManager` (through
/// `FileData::getChildrenListToDisplay`, ported separately); the unit
/// tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::file_data::{FileData, FileDataRef};

    /// `folder->getChildrenListToDisplay()`.
    pub fn children_list_to_display(folder: &FileData) -> Vec<FileDataRef> {
        folder.get_children_list_to_display().clone()
    }
}
#[cfg(test)]
use crate::app::guis::test_util::ext;

static LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// `class GuiFastSelect`.
pub struct GuiFastSelect {
    base: GuiComponentBase,

    sort_id: i32,
    letter_id: usize,

    scroll_dir: i32,
    scroll_accumulator: i32,

    background: Rc<RefCell<NinePatchComponent>>,
    sort_text: Rc<RefCell<TextComponent>>,
    letter_text: Rc<RefCell<TextComponent>>,

    game_list: IGameListViewRef,
}

impl GuiFastSelect {
    /// `GuiFastSelect(window, gamelist)`.
    pub fn new(gamelist: &IGameListViewRef) -> Self {
        let mut gui = Self {
            base: GuiComponentBase::new(),
            sort_id: 0,
            letter_id: 0,
            scroll_dir: 0,
            scroll_accumulator: 0,
            background: gui_component::make(NinePatchComponent::new("")),
            sort_text: gui_component::make(TextComponent::new()),
            letter_text: gui_component::make(TextComponent::new()),
            game_list: gamelist.clone(),
        };

        gui.set_position(
            renderer::get_screen_width() as f32 * 0.2,
            renderer::get_screen_height() as f32 * 0.2,
            0.0,
        );
        gui.set_size(
            renderer::get_screen_width() as f32 * 0.6,
            renderer::get_screen_height() as f32 * 0.6,
        );
        let size = gui.base.size();

        let theme = gui.game_list.borrow().get_theme();
        // Batocera has no fast select: with a `batocera` theme, what the
        // theme's `fastSelect` view does not style takes the menu look
        // (the frame, the title for the letter, the text for the sort)
        let menu = menu_theme();
        let menu = menu.themed.then_some(menu);

        {
            let mut background = gui.background.borrow_mut();
            if let Some(menu) = &menu {
                menu.apply_frame(&mut background);
            }
            background.apply_theme(&theme, "fastSelect", "windowBackground", PATH);
            background.fit_to(size, Vec3::ZERO, Vec2::ZERO);
        }
        gui.base.add_child(gui.background.clone());

        {
            let mut letter = gui.letter_text.borrow_mut();
            letter.set_size(size.x, size.y * 0.75);
            letter.set_horizontal_alignment(Alignment::Center);
            if let Some(menu) = &menu {
                letter.set_font(Some(menu.title_font()));
                letter.set_color(menu.title_color);
            }
            letter.apply_theme(&theme, "fastSelect", "letter", FONT_PATH | COLOR);
            // TODO - set font size
        }
        gui.base.add_child(gui.letter_text.clone());

        {
            let mut sort = gui.sort_text.borrow_mut();
            sort.set_position(0.0, size.y * 0.75, 0.0);
            sort.set_size(size.x, size.y * 0.25);
            sort.set_horizontal_alignment(Alignment::Center);
            if let Some(menu) = &menu {
                sort.set_font(Some(menu.text_font()));
                sort.set_color(menu.text_color);
            }
            sort.apply_theme(&theme, "fastSelect", "subtext", FONT_PATH | COLOR);
            // TODO - set font size
        }
        gui.base.add_child(gui.sort_text.clone());

        gui.sort_id = 0; // TODO
        gui.update_sort_text();

        // `getName()[0]`: '\0' for an empty name, never found
        let first = gui
            .game_list
            .borrow_mut()
            .get_cursor()
            .get_name()
            .bytes()
            .next()
            .unwrap_or(0);
        gui.letter_id = LETTERS.bytes().position(|l| l == first).unwrap_or(0);

        gui.scroll_dir = 0;
        gui.scroll_accumulator = 0;
        gui.scroll(); // initialize the letter value
        gui
    }

    /// `setScrollDir`.
    fn set_scroll_dir(&mut self, dir: i32) {
        self.scroll_dir = dir;
        self.scroll();
        self.scroll_accumulator = -500;
    }

    /// `scroll`.
    ///
    /// ES's `mLetterId` is a `size_t`: its `< 0` test never holds, and
    /// scrolling up from "A" wraps it to a huge value that
    /// `LETTERS.substr` rejects (`std::out_of_range`, ES terminates). The
    /// port goes to "Z", which is what the test was written for.
    fn scroll(&mut self) {
        let len = LETTERS.len() as i64;
        let mut id = self.letter_id as i64 + i64::from(self.scroll_dir);
        if id < 0 {
            id += len;
        } else if id >= len {
            id -= len;
        }
        self.letter_id = id as usize;

        self.letter_text
            .borrow_mut()
            .set_text(&LETTERS[self.letter_id..self.letter_id + 1]);
    }

    /// `updateSortText`.
    fn update_sort_text(&mut self) {
        let sort = file_sorts::get_sort_type(self.sort_id as u32);
        let ss = format!("<- {}{} ->", sort.icon, tr(sort.description));
        self.sort_text.borrow_mut().set_text(&ss);
    }

    /// `updateGameListSort`.
    fn update_game_list_sort(&mut self) {
        let sort = file_sorts::get_sort_type(self.sort_id as u32);

        let cursor = self.game_list.borrow_mut().get_cursor();
        let system = cursor.get_system();
        // Batocera: remembered for the system
        if file_sorts::get_system_sort_id(system.get_name()) != sort.id {
            file_sorts::set_system_sort_id(system.get_name(), sort.id);
            settings::save_file();
        }
        let root = system.get_root_folder();
        root.sort(&sort); // will also recursively sort children

        // notify that the root folder was sorted
        self.game_list
            .borrow_mut()
            .on_file_changed(root, FileChangeType::FileSorted);
    }

    /// `updateGameListCursor`.
    fn update_game_list_cursor(&mut self) {
        let cursor = self.game_list.borrow_mut().get_cursor();
        let parent = cursor.get_parent().expect("the cursor has a parent");
        let list = ext::children_list_to_display(&parent);

        // only skip by letter when the sort mode is alphabetical
        let sort = file_sorts::get_sort_type(self.sort_id as u32);
        if sort.comparison_function != Comparator::Name {
            return;
        }

        let letter = LETTERS.as_bytes()[self.letter_id] as c_char;
        // find the first entry in the list that either exactly matches our target letter or is beyond our target letter
        for it in &list {
            // a `char`: signed or not, like the target's
            let check = it.get_name().bytes().next().unwrap_or(b'A') as c_char;

            // if there's an exact match or we've passed it, set the cursor to this one
            if check == letter
                || (sort.ascending && check > letter)
                || (!sort.ascending && check < letter)
            {
                self.game_list.borrow_mut().set_cursor(it, false);
                break;
            }
        }
    }

    /// `mLetterText` and `mSortText` texts.
    pub fn texts(&self) -> (String, String) {
        (
            self.letter_text.borrow().text().to_owned(),
            self.sort_text.borrow().text().to_owned(),
        )
    }
}

impl GuiComponent for GuiFastSelect {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value == 0 && config.is_mapped_to("select", input) {
            // the user let go of select; make our changes to the gamelist and close this gui
            self.update_game_list_sort();
            self.update_game_list_cursor();
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        if config.is_mapped_like("up", input) {
            if input.value != 0 {
                self.set_scroll_dir(-1);
            } else {
                self.set_scroll_dir(0);
            }

            return true;
        } else if config.is_mapped_like("down", input) {
            if input.value != 0 {
                self.set_scroll_dir(1);
            } else {
                self.set_scroll_dir(0);
            }

            return true;
        } else if config.is_mapped_like("left", input) && input.value != 0 {
            self.sort_id = (self.sort_id + 1) % file_sorts::get_sort_types().len() as i32;
            self.update_sort_text();
            return true;
        } else if config.is_mapped_like("right", input) && input.value != 0 {
            self.sort_id -= 1;
            if self.sort_id < 0 {
                self.sort_id += file_sorts::get_sort_types().len() as i32;
            }

            self.update_sort_text();
            return true;
        }

        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        if self.scroll_dir != 0 {
            self.scroll_accumulator += delta_time;
            while self.scroll_accumulator >= 150 {
                self.scroll();
                self.scroll_accumulator -= 150;
            }
        }

        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::test_util::{
        self, DOWN, FakeView, Fixture, LEFT, RIGHT, SELECT, UP, key,
    };

    /// The sort text of a sort id (with Batocera's icon).
    fn sort_text(id: u32) -> String {
        let sort = file_sorts::get_sort_type(id);
        format!("<- {}{} ->", sort.icon, tr(sort.description))
    }

    fn open(view: &Rc<RefCell<FakeView>>) -> Rc<RefCell<GuiFastSelect>> {
        let view: IGameListViewRef = view.clone();
        let gui = gui_component::make(GuiFastSelect::new(&view));
        window::push_gui(gui.clone());
        gui
    }

    #[test]
    fn letters_and_sorts() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Contra.nes", "Metroid.nes", "Zelda.nes"]);
        let metroid = test_util::child(system.get_root_folder(), "Metroid");
        let view = FakeView::new(&metroid);
        let gui = open(&view);
        let cfg = test_util::keyboard();
        assert_eq!(gui.borrow().texts(), ("M".to_owned(), sort_text(0)));
        assert_eq!(
            gui.borrow().get_position(),
            Vec3::new(1280.0 * 0.2, 720.0 * 0.2, 0.0)
        );
        assert_eq!(
            gui.borrow().get_size(),
            Vec2::new(1280.0 * 0.6, 720.0 * 0.6)
        );

        // holding down: one letter at once, then one every 150ms after 500ms
        key(&cfg, DOWN, 1);
        assert_eq!(gui.borrow().texts().0, "N");
        window::update(649);
        assert_eq!(gui.borrow().texts().0, "N");
        window::update(1);
        assert_eq!(gui.borrow().texts().0, "O");
        window::update(300);
        assert_eq!(gui.borrow().texts().0, "Q");
        key(&cfg, DOWN, 0);
        window::update(1000);
        assert_eq!(gui.borrow().texts().0, "Q");

        // left: next sort, right: previous (wrapping)
        test_util::press(&cfg, LEFT);
        assert_eq!(gui.borrow().texts().1, sort_text(1));
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, RIGHT);
        // Batocera's sorts: 28
        assert_eq!(gui.borrow().texts().1, sort_text(27));
        test_util::press(&cfg, LEFT);

        // up from A goes to Z (ES terminates there)
        for _ in 0..16 {
            test_util::press(&cfg, UP);
        }
        assert_eq!(gui.borrow().texts().0, "A");
        test_util::press(&cfg, UP);
        assert_eq!(gui.borrow().texts().0, "Z");
        test_util::press(&cfg, DOWN);
        assert_eq!(gui.borrow().texts().0, "A");
    }

    #[test]
    fn releasing_select_sorts_and_moves_the_cursor() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Contra.nes", "Metroid.nes", "Zelda.nes"]);
        let root = system.get_root_folder();
        let metroid = test_util::child(root, "Metroid");
        let view = FakeView::new(&metroid);
        let cfg = test_util::keyboard();

        // "N" in name ascending: the first name after it
        let _gui = open(&view);
        test_util::press(&cfg, DOWN);
        key(&cfg, SELECT, 1);
        assert_eq!(window::get_gui_stack_size(), 1);
        key(&cfg, SELECT, 0);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert_eq!(
            test_util::ext::take_log(),
            ["view changed NES FileSorted", "view cursor Zelda false"]
        );

        // "N" in name descending: the first name before it
        let _gui = open(&view);
        test_util::press(&cfg, UP);
        test_util::press(&cfg, LEFT);
        key(&cfg, SELECT, 0);
        assert_eq!(root.get_sort_description(), "name, descending");
        assert_eq!(test_util::names(root), ["Zelda", "Metroid", "Contra"]);
        // remembered for the system (Batocera)
        assert_eq!(file_sorts::get_system_sort_id("nes"), 1);
        assert_eq!(
            test_util::ext::take_log(),
            ["view changed NES FileSorted", "view cursor Metroid false"]
        );

        // other sorts don't move the cursor
        let _gui = open(&view);
        test_util::press(&cfg, LEFT);
        test_util::press(&cfg, LEFT);
        key(&cfg, SELECT, 0);
        assert_eq!(root.get_sort_description(), "rating, ascending");
        assert_eq!(test_util::ext::take_log(), ["view changed NES FileSorted"]);
    }
}
