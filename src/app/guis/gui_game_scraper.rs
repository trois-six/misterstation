//! Port of `es-app/src/guis/GuiGameScraper.{h,cpp}`: scraping one game
//! (from the metadata editor) with a [`ScraperSearchComponent`] that never
//! accepts a result on its own.
//!
//! `delete this` is [`window::remove_gui`]. The button callbacks capture
//! what they use (shared components, the GUI's id); `mGrid.resetCursor()`
//! after "INPUT" runs once the button press is handled, because the grid
//! is dispatching that press.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::app::components::scraper_search_component::{
    AcceptCallback, ScraperSearchComponent, SearchType,
};
use crate::app::scrapers::scraper::{ScraperSearchParams, ScraperSearchResult};
use crate::core::components::button_component::ButtonComponent;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::menu_component::{MenuFrameShader, make_button_grid};
use crate::core::components::menu_theme::{full_screen_menus, menu_theme};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// `std::function<void(const ScraperSearchResult&)>`.
pub type DoneFunc = Rc<dyn Fn(&ScraperSearchResult)>;

/// `class GuiGameScraper`.
pub struct GuiGameScraper {
    base: GuiComponentBase,

    close: Rc<Cell<bool>>,

    grid: Rc<RefCell<ComponentGrid>>,
    r#box: Rc<RefCell<NinePatchComponent>>,

    game_name: Rc<RefCell<TextComponent>>,
    system_name: Rc<RefCell<TextComponent>>,
    search: Rc<RefCell<ScraperSearchComponent>>,
    button_grid: Rc<RefCell<ComponentGrid>>,

    /// `mSearchParams`, shared with the search popup, which writes the
    /// entered name to it.
    search_params: Rc<RefCell<ScraperSearchParams>>,

    /// Batocera's `mBox.setPostProcessShader(Background.menuShader)`:
    /// inactive without one (every RetroPie theme).
    menu_shader: MenuFrameShader,
}

/// `mGrid.resetCursor()` once the current input has been handled.
fn reset_cursor_later(grid: &Rc<RefCell<ComponentGrid>>) {
    let grid = grid.clone();
    window::defer(move || grid.borrow_mut().reset_cursor());
}

/// `text->getFont()->getLetterHeight()`.
fn letter_height(text: &Rc<RefCell<TextComponent>>) -> f32 {
    text.borrow()
        .get_font()
        .map_or(0.0, |f| f.get_letter_height())
}

impl GuiGameScraper {
    /// `GuiGameScraper(window, params, doneFunc)`.
    pub fn new(params: ScraperSearchParams, done_func: DoneFunc) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 7)));
        let r#box = gui_component::make(NinePatchComponent::new(":/frame.png"));
        // Batocera: the menu theme's frame (ES's by default)
        let theme = menu_theme();
        theme.apply_frame(&mut r#box.borrow_mut());
        let search_params = Rc::new(RefCell::new(params.clone()));
        let close = Rc::new(Cell::new(false));

        power_saver::pause();
        base.add_child(r#box.clone());
        base.add_child(grid.clone());

        // row 0 is a spacer

        let game_name = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(&file_system_util::get_file_name(params.game.get_path())),
            // Batocera: the menu theme's text font and color (ES's
            // FONT_SIZE_MEDIUM and 0x777777FF by default)
            theme.text_font(),
            theme.text_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(game_name.clone(), Vec2i::new(0, 1), false, true);

        // row 2 is a spacer

        let system_name = gui_component::make(TextComponent::with_text(
            &string_util::to_upper(params.system.get_full_name()),
            // Batocera: the menu theme's small text
            theme.text_small_font(),
            if theme.themed {
                theme.text_small_color
            } else {
                0x888888FF
            },
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(system_name.clone(), Vec2i::new(0, 3), false, true);

        // row 4 is a spacer

        // ScraperSearchComponent
        let search = ScraperSearchComponent::new(SearchType::NeverAutoAccept);
        grid.borrow_mut()
            .set_entry(search.clone(), Vec2i::new(0, 5), true, true);

        // buttons
        let input_search = search.clone();
        let input_params = search_params.clone();
        let input_grid = grid.clone();
        let buttons = vec![
            gui_component::make(ButtonComponent::new(
                tr("INPUT"),
                "search",
                Some(Rc::new(move || {
                    input_search.borrow_mut().open_input_screen(&input_params);
                    reset_cursor_later(&input_grid);
                })),
            )),
            gui_component::make(ButtonComponent::new(
                tr("CANCEL"),
                "cancel",
                Some(Rc::new(move || window::remove_gui(id))),
            )),
        ];
        let button_grid = make_button_grid(&buttons);

        grid.borrow_mut()
            .set_entry(button_grid.clone(), Vec2i::new(0, 6), true, false);

        // we call this->close() instead of just delete this; in the accept callback:
        // this is because of how GuiComponent::update works.  if it was just delete this, this would happen when the metadata resolver is done:
        //     GuiGameScraper::update()
        //       GuiComponent::update()
        //         it = mChildren.cbegin();
        //         mBox::update()
        //         it++;
        //         mSearchComponent::update()
        //           acceptCallback -> delete this
        //         it++; // error, mChildren has been deleted because it was part of this

        // so instead we do this:
        //     GuiGameScraper::update()
        //       GuiComponent::update()
        //         it = mChildren.cbegin();
        //         mBox::update()
        //         it++;
        //         mSearchComponent::update()
        //           acceptCallback -> close() -> mClose = true
        //         it++; // ok
        //       if(mClose)
        //         delete this;
        let accept_close = close.clone();
        let accept: AcceptCallback = Rc::new(move |result: &ScraperSearchResult| {
            done_func(result);
            // close()
            accept_close.set(true);
        });
        {
            let mut s = search.borrow_mut();
            s.set_accept_callback(Some(accept));
            s.set_cancel_callback(Some(Rc::new(move || window::remove_gui(id))));
        }

        let mut gui = Self {
            base,
            close,
            grid,
            r#box,
            game_name,
            system_name,
            search,
            button_grid,
            search_params,
            menu_shader: MenuFrameShader::from_menu_theme(),
        };

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if !theme.themed {
            gui.set_size(sw * 0.95, sh * 0.747);
        } else if full_screen_menus() {
            // Batocera: full-screen menus
            gui.set_size(sw, sh);
        } else {
            // Batocera's size
            gui.set_size(sw * 0.90, sh * 0.85);
        }
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );

        gui.grid.borrow_mut().reset_cursor();
        gui.search.borrow_mut().search(&params); // start the search
        gui
    }

    /// The id `delete this` removes (also known before the GUI is pushed).
    pub fn gui_id(&self) -> ComponentId {
        self.base.id()
    }

    /// `mSearch`.
    pub fn search(&self) -> &Rc<RefCell<ScraperSearchComponent>> {
        &self.search
    }

    /// `mSearchParams`.
    pub fn search_params(&self) -> &Rc<RefCell<ScraperSearchParams>> {
        &self.search_params
    }

    /// `mGrid`.
    pub fn grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.grid
    }

    /// `mGameName` and `mSystemName` texts.
    pub fn titles(&self) -> (String, String) {
        (
            self.game_name.borrow().text().to_owned(),
            self.system_name.borrow().text().to_owned(),
        )
    }
}

impl GuiComponent for GuiGameScraper {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.r#box
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        let game_name_height = letter_height(&self.game_name);
        let system_name_height = letter_height(&self.system_name);
        let button_grid_height = self.button_grid.borrow().get_size().y;
        let mut grid = self.grid.borrow_mut();
        grid.set_row_height_perc(0, 0.04, false);
        grid.set_row_height_perc(1, game_name_height / size.y, false); // game name
        grid.set_row_height_perc(2, 0.04, false);
        grid.set_row_height_perc(3, system_name_height / size.y, false); // system name
        grid.set_row_height_perc(4, 0.04, false);
        grid.set_row_height_perc(6, button_grid_height / size.y, false); // buttons
        grid.set_size_v(size);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_back(), input) && input.value != 0
        {
            power_saver::resume();
            // delete this
            window::remove_gui(self.id());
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
        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);

        if self.close.get() {
            // delete this
            window::remove_gui(self.id());
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.grid.borrow_mut().get_help_prompts()
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` drawn under
    /// the frame (nothing more without one).
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        if self.menu_shader.is_active() {
            self.menu_shader
                .render(&mut self.r#box.borrow_mut(), &trans);
        }
        self.base.render_children(&trans);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::app::components::scraper_search_component::tests::{png, screenscraper_game};
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture, RIGHT, START};
    use crate::app::platform_id::PlatformId;
    use crate::app::scrapers::scraper::test_util::TestServer;
    use crate::app::scrapers::screen_scraper::test_api_url;
    use crate::core::components::i_list::IListComponent;
    use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;

    type Log = Rc<RefCell<Vec<String>>>;

    fn update_until(done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            window::update(16);
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn open(fx: &Fixture, log: &Log) -> (Rc<RefCell<GuiGameScraper>>, TestServer, TestServer) {
        let images = TestServer::start(vec![("/img.png".to_owned(), png())]);
        let api = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            screenscraper_game(&images.base, "Sonic The Hedgehog"),
        )]);
        test_api_url::set(Some(format!("{}/api2", api.base)));
        // ScreenScraper only, ES's single picture
        crate::core::settings::set_string(
            "DisabledManualScrapers",
            "TheGamesDB;HfsDB;IGDB;ArcadeDB",
        );
        crate::core::settings::set_string("ScrapperImageSrc", "box-2D");
        crate::core::settings::set_string("ScrapperThumbSrc", "");
        crate::core::settings::set_string("ScrapperLogoSrc", "");
        let system = fx.system("megadrive", &[PlatformId::SegaMegaDrive], &["Sonic.zip"]);
        let game = test_util::child(system.get_root_folder(), "Sonic");
        let done = log.clone();
        let gui = gui_component::make(GuiGameScraper::new(
            ScraperSearchParams {
                system,
                game,
                name_override: String::new(),
            },
            Rc::new(move |r: &ScraperSearchResult| {
                done.borrow_mut().push(format!(
                    "done {} {}",
                    r.mdl.get("name"),
                    !r.mdl.get("image").is_empty()
                ));
            }),
        ));
        window::push_gui(gui.clone());
        window::flush_deferred();
        (gui, images, api)
    }

    #[test]
    fn accepting_a_result_calls_back_and_closes() {
        let fx = Fixture::new();
        let log = Log::default();
        let (gui, _images, _api) = open(&fx, &log);
        assert_eq!(
            gui.borrow().titles(),
            ("SONIC.ZIP".to_owned(), "MEGADRIVE".to_owned())
        );
        // centered, ES's size
        assert_eq!(gui.borrow().get_size(), Vec2::new(1216.0, 720.0 * 0.747));
        assert_eq!(gui.borrow().get_position().x, 32.0);

        let search = gui.borrow().search().clone();
        update_until(|| search.borrow().result_list().borrow().size() == 1);
        let cfg = test_util::keyboard();
        test_util::press(&cfg, A);
        update_until(|| !log.borrow().is_empty());
        assert_eq!(*log.borrow(), ["done Sonic The Hedgehog true"]);
        // closed at the end of the update that accepted
        assert_eq!(window::get_gui_stack_size(), 0);
        test_api_url::set(None);
    }

    #[test]
    fn input_cancel_and_back() {
        let fx = Fixture::new();
        let log = Log::default();
        let (gui, _images, api) = open(&fx, &log);
        let cfg = test_util::keyboard();
        let search = gui.borrow().search().clone();
        update_until(|| search.borrow().result_list().borrow().size() == 1);

        // the buttons: INPUT opens the search popup, the cursor goes back
        // to the results
        test_util::press(&cfg, DOWN);
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert!(
            gui.borrow_mut()
                .get_help_prompts()
                .contains(&p("a", "search"))
        );
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 2);
        assert!(
            window::peek_gui()
                .unwrap()
                .borrow()
                .as_any()
                .is::<GuiTextEditPopup>()
        );
        assert_eq!(gui.borrow().grid().borrow().cursor(), Vec2i::new(0, 5));
        // the on-screen keyboard: A edits the text field, RETURN stops,
        // START accepts
        test_util::press(&cfg, A);
        window::text_input("!");
        test_util::press(&cfg, A);
        test_util::press(&cfg, START);
        assert_eq!(
            gui.borrow().search_params().borrow().name_override,
            "Sonic!"
        );
        update_until(|| search.borrow().result_list().borrow().size() == 1);
        assert!(
            api.requests()
                .iter()
                .any(|r| r.ends_with("&recherche=Sonic%21&systemeid=1"))
        );

        // CANCEL
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 0);

        // B
        let (_gui, _images, _api) = open(&fx, &log);
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert!(log.borrow().is_empty());
        test_api_url::set(None);
    }

    /// A `batocera` menu theme: the texts take the menu theme's fonts and
    /// colors, the window Batocera's size, and the `menuShader` shows
    /// under the frame, computed once. RetroPie themes: ES's.
    #[test]
    fn batocera_menu_theme_styles_the_scraper() {
        use crate::core::components::test_util as core_util;
        let fx = Fixture::new();
        let log = Log::default();
        let rec = core_util::Recorder::install(1280, 720);
        core_util::use_blur_menu_theme(true);
        let (gui, _images, _api) = open(&fx, &log);
        {
            let g = gui.borrow();
            assert_eq!(g.game_name.borrow().get_color(), 0x969696FF);
            assert_eq!(g.system_name.borrow().get_color(), 0x646464FF);
            assert_eq!(g.get_size(), Vec2::new(1280.0 * 0.90, 720.0 * 0.85));
        }
        let first = core_util::draw_over_flat(&rec, &mut *gui.borrow_mut());
        let layers = core_util::menu_shader_layers(&first);
        assert_eq!(layers.len(), 1);
        let texture = layers[0].texture.clone().unwrap();
        let again = core_util::draw_over_flat(&rec, &mut *gui.borrow_mut());
        assert!(Rc::ptr_eq(
            &texture,
            core_util::menu_shader_layers(&again)[0]
                .texture
                .as_ref()
                .unwrap()
        ));
        test_util::clear_stack();

        core_util::use_blur_menu_theme(false);
        let (gui, _images2, _api2) = open(&fx, &log);
        {
            let g = gui.borrow();
            assert_eq!(g.game_name.borrow().get_color(), 0x777777FF);
            assert_eq!(g.system_name.borrow().get_color(), 0x888888FF);
            assert_eq!(g.get_size(), Vec2::new(1280.0 * 0.95, 720.0 * 0.747));
        }
        let frame = core_util::draw_over_flat(&rec, &mut *gui.borrow_mut());
        assert!(core_util::menu_shader_layers(&frame).is_empty());
        test_util::clear_stack();
        test_api_url::set(None);
    }
}
