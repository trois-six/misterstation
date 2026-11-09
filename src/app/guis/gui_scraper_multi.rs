//! Port of `es-app/src/guis/GuiScraperMulti.{h,cpp}`: scrapes a queue of
//! games one after the other, accepting the first result (automatic) or
//! letting the user pick (approve results), then shows a summary.
//!
//! The members ES's callbacks touch (the queue, the counters, the system
//! and subtitle texts, the search component) live in a shared `State`.
//! The search component calls its accept / skip callbacks while it is
//! borrowed (from its `update` or `input`); `acceptResult` / `skip` start
//! the next search on that same component, so they run once the current
//! event has been handled ([`window::defer`]), before anything else.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use crate::app::components::scraper_search_component::{ScraperSearchComponent, SearchType};
use crate::app::gamelist::update_gamelist;
use crate::app::meta_data::MetaDataList;
use crate::app::scrapers::scraper::{ScraperSearchParams, ScraperSearchResult};
use crate::app::system_data;
use crate::core::components::button_component::ButtonComponent;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::menu_component::{MenuFrameShader, make_button_grid};
use crate::core::components::menu_theme::{full_screen_menus, menu_theme};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::locale::{self, tr};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING, Font};
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// What this GUI calls on `ViewController` (ported separately); the unit
/// tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::system_data::SystemDataRef;
    use crate::app::views::view_controller;

    /// `ViewController::get()->reloadGameListView(system, false)`.
    pub fn reload_game_list_view(system: &SystemDataRef) {
        view_controller::get().reload_game_list_view_for(system, false);
    }
}
#[cfg(test)]
use crate::app::guis::test_util::ext;

/// The members ES's callbacks reach through `this`.
struct State {
    id: ComponentId,

    total_games: u32,
    current_game: Cell<u32>,
    total_successful: Cell<u32>,
    total_skipped: Cell<u32>,
    /// `mSearchQueue`; the front is shared with the search popup, which
    /// writes the entered name to it (ES passes a reference to it).
    search_queue: RefCell<VecDeque<Rc<RefCell<ScraperSearchParams>>>>,

    system: Rc<RefCell<TextComponent>>,
    subtitle: Rc<RefCell<TextComponent>>,
    search_comp: Rc<RefCell<ScraperSearchComponent>>,

    /// `mIsProcessing`.
    processing: Cell<bool>,
}

impl State {
    /// `doNextSearch`.
    fn do_next_search(&self) {
        let front = self.search_queue.borrow().front().cloned();
        let Some(front) = front else {
            self.finish();
            return;
        };

        let params = front.borrow().clone();
        // update title
        self.system
            .borrow_mut()
            .set_text(&string_util::to_upper(params.system.get_full_name()));

        // update subtitle
        let ss = locale::fmt(
            tr("GAME {} OF {} - {}"),
            &[
                &(self.current_game.get() + 1),
                &self.total_games,
                &string_util::to_upper(&file_system_util::get_file_name(params.game.get_path())),
            ],
        );
        self.subtitle.borrow_mut().set_text(&ss);

        self.search_comp.borrow_mut().search(&params);
    }

    /// `acceptResult`.
    ///
    /// ES bug fixed: ES replaces the game's whole metadata by the result's,
    /// which resets what the user set and no scraper returns: `favorite`,
    /// `hidden`, `kidgame`, `sortname` and the statistics (`playcount`,
    /// `lastplayed`), saved at once to `gamelist.xml`. These are restored
    /// from the previous metadata, as the single game scraper (through
    /// `GuiMetaDataEd::fetchDone`) keeps the statistics.
    fn accept_result(&self, result: &ScraperSearchResult) {
        let search = self
            .search_queue
            .borrow()
            .front()
            .cloned()
            .expect("acceptResult with an empty queue");
        let search = search.borrow();

        {
            let mut metadata = search.game.metadata.borrow_mut();
            let previous = std::mem::replace(&mut *metadata, result.mdl.clone());
            keep_user_metadata(&mut metadata, &previous);
        }
        update_gamelist(&search.system);

        self.search_queue.borrow_mut().pop_front();
        self.current_game.set(self.current_game.get() + 1);
        self.total_successful.set(self.total_successful.get() + 1);
        drop(search);
        self.do_next_search();
    }

    /// `skip`.
    fn skip(&self) {
        self.search_queue.borrow_mut().pop_front();
        self.current_game.set(self.current_game.get() + 1);
        self.total_skipped.set(self.total_skipped.get() + 1);
        self.do_next_search();
    }

    /// `finish`.
    fn finish(&self) {
        let successful = self.total_successful.get();
        let skipped = self.total_skipped.get();
        let mut ss = String::new();
        if successful == 0 {
            ss += tr("NO GAMES WERE SCRAPED.");
        } else {
            // ES quirk: "GAME" for 0 too (only more than one is plural)
            ss += &locale::fmt(
                locale::ngettext_above_one(
                    "{} GAME SUCCESSFULLY SCRAPED!",
                    "{} GAMES SUCCESSFULLY SCRAPED!",
                    successful as u64,
                ),
                &[&successful],
            );

            if skipped > 0 {
                ss += "\n";
                ss += &locale::fmt(
                    locale::ngettext_above_one(
                        "{} GAME SKIPPED.",
                        "{} GAMES SKIPPED.",
                        skipped as u64,
                    ),
                    &[&skipped],
                );
            }
        }

        let id = self.id;
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            &ss,
            tr("OK"),
            Some(Rc::new(move || window::remove_gui(id))),
            "",
            None,
            "",
            None,
        )));

        self.processing.set(false);
        power_saver::resume();
    }
}

/// `class GuiScraperMulti`.
pub struct GuiScraperMulti {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    subtitle: Rc<RefCell<TextComponent>>,
    system: Rc<RefCell<TextComponent>>,
    button_grid: Rc<RefCell<ComponentGrid>>,

    state: Rc<State>,

    /// The menu theme's `menuShader` under the frame (Batocera's popups):
    /// inactive without one (every RetroPie theme).
    menu_shader: MenuFrameShader,
}

/// `mGrid.resetCursor()` once the current input has been handled (the grid
/// is dispatching the button press).
fn reset_cursor_later(grid: &Rc<RefCell<ComponentGrid>>) {
    let grid = grid.clone();
    window::defer(move || grid.borrow_mut().reset_cursor());
}

impl GuiScraperMulti {
    /// `GuiScraperMulti(window, searches, approveResults)`.
    pub fn new(searches: &VecDeque<ScraperSearchParams>, approve_results: bool) -> Self {
        assert!(!searches.is_empty());

        let mut base = GuiComponentBase::new();
        let id = base.id();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        // Batocera: the menu theme's frame (ES's by default)
        let theme = menu_theme();
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 5)));
        base.add_child(background.clone());
        base.add_child(grid.clone());

        power_saver::pause();
        // mIsProcessing = true (State::processing)

        let total_games = searches.len() as u32;

        // set up grid
        let title = gui_component::make(TextComponent::with_text(
            tr("SCRAPING IN PROGRESS"),
            // Batocera: the menu theme's title, text and small text (ES's
            // fonts and colors by default)
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(title.clone(), Vec2i::new(0, 0), false, true);

        let system = gui_component::make(TextComponent::with_text(
            tr("SYSTEM"),
            theme.text_font(),
            theme.text_color,
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(system.clone(), Vec2i::new(0, 1), false, true);

        let subtitle = gui_component::make(TextComponent::with_text(
            "subtitle text",
            theme.text_small_font(),
            if theme.themed {
                theme.text_small_color
            } else {
                0x888888FF
            },
            Alignment::Center,
        ));
        grid.borrow_mut()
            .set_entry(subtitle.clone(), Vec2i::new(0, 2), false, true);

        let search_comp = ScraperSearchComponent::new(if approve_results {
            SearchType::AlwaysAcceptMatchingCrc
        } else {
            SearchType::AlwaysAcceptFirstResult
        });

        let state = Rc::new(State {
            id,
            total_games,
            current_game: Cell::new(0),
            total_successful: Cell::new(0),
            total_skipped: Cell::new(0),
            search_queue: RefCell::new(
                searches
                    .iter()
                    .map(|s| Rc::new(RefCell::new(s.clone())))
                    .collect(),
            ),
            system: system.clone(),
            subtitle: subtitle.clone(),
            search_comp: search_comp.clone(),
            processing: Cell::new(true),
        });

        {
            // the component owns these callbacks and the state owns the
            // component: they reach the state through a weak reference
            let weak: Weak<State> = Rc::downgrade(&state);
            let accept_state = weak.clone();
            let skip_state = weak.clone();
            let cancel_state = weak;
            let mut s = search_comp.borrow_mut();
            s.set_accept_callback(Some(Rc::new(move |result: &ScraperSearchResult| {
                let state = accept_state.clone();
                let result = result.clone();
                window::defer(move || {
                    if let Some(state) = state.upgrade() {
                        state.accept_result(&result);
                    }
                });
            })));
            s.set_skip_callback(Some(Rc::new(move || {
                let state = skip_state.clone();
                window::defer(move || {
                    if let Some(state) = state.upgrade() {
                        state.skip();
                    }
                });
            })));
            s.set_cancel_callback(Some(Rc::new(move || {
                if let Some(state) = cancel_state.upgrade() {
                    state.finish();
                }
            })));
        }
        let can_focus =
            search_comp.borrow().get_search_type() != SearchType::AlwaysAcceptFirstResult;
        grid.borrow_mut()
            .set_entry(search_comp.clone(), Vec2i::new(0, 3), can_focus, true);

        let mut buttons = Vec::new();

        if approve_results {
            let input_state = state.clone();
            let input_grid = grid.clone();
            buttons.push(gui_component::make(ButtonComponent::new(
                tr("INPUT"),
                "search",
                Some(Rc::new(move || {
                    let front = input_state.search_queue.borrow().front().cloned();
                    if let Some(front) = front {
                        input_state
                            .search_comp
                            .borrow_mut()
                            .open_input_screen(&front);
                    }
                    reset_cursor_later(&input_grid);
                })),
            )));

            let skip_state = state.clone();
            let skip_grid = grid.clone();
            buttons.push(gui_component::make(ButtonComponent::new(
                tr("SKIP"),
                "skip",
                Some(Rc::new(move || {
                    skip_state.skip();
                    reset_cursor_later(&skip_grid);
                })),
            )));
        }

        let stop_state = state.clone();
        buttons.push(gui_component::make(ButtonComponent::new(
            tr("STOP"),
            "stop (progress saved)",
            Some(Rc::new(move || stop_state.finish())),
        )));

        let button_grid = make_button_grid(&buttons);
        grid.borrow_mut()
            .set_entry(button_grid.clone(), Vec2i::new(0, 4), true, false);

        // `~GuiScraperMulti` runs when the GUI is deleted, while the view
        // controller still exists (see `window::set_close_hook`)
        window::set_close_hook(id, Rc::new(reload_all_game_list_views));

        let mut gui = Self {
            base,
            background,
            grid,
            title,
            subtitle,
            system,
            button_grid,
            state,
            menu_shader: MenuFrameShader::from_menu_theme(),
        };

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if full_screen_menus() {
            // Batocera: full-screen menus
            gui.set_size(sw, sh);
        } else {
            gui.set_size(sw * 0.95, sh * 0.849);
        }
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );

        gui.state.do_next_search();
        gui
    }

    /// `mSearchComp`.
    pub fn search_comp(&self) -> &Rc<RefCell<ScraperSearchComponent>> {
        &self.state.search_comp
    }

    /// `mSystem` and `mSubtitle` texts.
    pub fn progress_texts(&self) -> (String, String) {
        (
            self.system.borrow().text().to_owned(),
            self.subtitle.borrow().text().to_owned(),
        )
    }

    /// `mTotalSuccessful`, `mTotalSkipped`.
    pub fn totals(&self) -> (u32, u32) {
        (
            self.state.total_successful.get(),
            self.state.total_skipped.get(),
        )
    }

    /// `mGrid`.
    pub fn grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.grid
    }
}

/// `~GuiScraperMulti`.
fn reload_all_game_list_views() {
    // view type probably changed (basic -> detailed)
    for it in system_data::system_vector() {
        ext::reload_game_list_view(&it);
    }
}

impl Drop for GuiScraperMulti {
    /// `~GuiScraperMulti`, for a GUI dropped without being removed from
    /// the window (it has already run otherwise).
    fn drop(&mut self) {
        window::run_close_hook(self.base.id());
    }
}

/// What batch scraping keeps of the game's previous metadata (see
/// `accept_result`): the user's flags, sort name and the statistics,
/// which no scraper returns. The media paths (image, video, marquee,
/// thumbnail) are the result's, as in ES.
fn keep_user_metadata(metadata: &mut MetaDataList, previous: &MetaDataList) {
    for mdd in previous.get_mdd() {
        // ES bug fixed: the user's sort name was replaced by the result's
        // (always empty)
        if (mdd.is_statistic || matches!(mdd.key, "favorite" | "hidden" | "kidgame" | "sortname"))
            && let Some(value) = previous.get_opt(mdd.key)
        {
            metadata.set(mdd.key, value.to_owned());
        }
    }
}

/// `text->getFont()->getLetterHeight()` / `getHeight()`.
fn font_of(text: &Rc<RefCell<TextComponent>>) -> Option<Rc<Font>> {
    text.borrow().get_font()
}

impl GuiComponent for GuiScraperMulti {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        let title_h = font_of(&self.title).map_or(0.0, |f| f.get_letter_height());
        let system_h = font_of(&self.system).map_or(0.0, |f| f.get_letter_height());
        let subtitle_h =
            font_of(&self.subtitle).map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING));
        let button_grid_h = self.button_grid.borrow().get_size().y;
        let mut grid = self.grid.borrow_mut();
        grid.set_row_height_perc(0, title_h * 1.9725 / size.y, false);
        grid.set_row_height_perc(1, (system_h + 2.0) / size.y, false);
        grid.set_row_height_perc(2, subtitle_h * 1.75 / size.y, false);
        grid.set_row_height_perc(4, button_grid_h / size.y, false);
        grid.set_size_v(size);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.grid.borrow_mut().get_help_prompts()
    }

    /// `GuiComponent::render`, with the menu theme's `menuShader` drawn
    /// under the frame (nothing more without one).
    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        if self.menu_shader.is_active() {
            self.menu_shader
                .render(&mut self.background.borrow_mut(), &trans);
        }
        self.base.render_children(&trans);
    }

    /// `mIsProcessing`.
    fn is_processing(&self) -> bool {
        self.state.processing.get()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::app::components::scraper_search_component::tests::{png, screenscraper_game};
    use crate::app::file_data::FileDataRef;
    use crate::app::guis::test_util::{self, A, DOWN, Fixture, RIGHT};
    use crate::app::platform_id::PlatformId;
    use crate::app::scrapers::scraper::test_util::TestServer;
    use crate::app::scrapers::screen_scraper::test_api_url;
    use crate::app::system_data::{SystemDataRef, with_system_vector};
    use crate::core::components::i_list::IListComponent;

    fn update_until(done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            window::update(16);
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn msg_text() -> Option<String> {
        let top = window::peek_gui()?;
        let top = top.borrow();
        let msg = top.as_any().downcast_ref::<GuiMsgBox>()?;
        Some(msg.msg().borrow().text().to_owned())
    }

    struct Setup {
        _images: TestServer,
        api: TestServer,
        system: SystemDataRef,
        games: Vec<FileDataRef>,
    }

    fn setup(fx: &Fixture, api_routes: bool) -> Setup {
        let images = TestServer::start(vec![("/img.png".to_owned(), png())]);
        let api = TestServer::start(if api_routes {
            vec![(
                "/api2/jeuInfos.php".to_owned(),
                screenscraper_game(&images.base, "Sonic The Hedgehog"),
            )]
        } else {
            Vec::new()
        });
        test_api_url::set(Some(format!("{}/api2", api.base)));
        // ES's single picture
        crate::core::settings::set_string("ScrapperImageSrc", "box-2D");
        crate::core::settings::set_string("ScrapperThumbSrc", "");
        crate::core::settings::set_string("ScrapperLogoSrc", "");
        let system = fx.system(
            "megadrive",
            &[PlatformId::SegaMegaDrive],
            &["Sonic.zip", "Columns.zip"],
        );
        with_system_vector(|v| v.push(system.clone()));
        let games = system
            .get_root_folder()
            .get_children()
            .iter()
            .cloned()
            .collect();
        Setup {
            _images: images,
            api,
            system,
            games,
        }
    }

    fn searches(s: &Setup) -> VecDeque<ScraperSearchParams> {
        s.games
            .iter()
            .map(|g| ScraperSearchParams {
                system: s.system.clone(),
                game: g.clone(),
                name_override: String::new(),
            })
            .collect()
    }

    #[test]
    fn automatic_scraping_accepts_every_first_result_and_saves() {
        let fx = Fixture::new();
        let s = setup(&fx, true);
        {
            let mut md = s.games[0].metadata.borrow_mut();
            md.set("playcount", "3");
            md.set("lastplayed", "20201024T201500");
            md.set("favorite", "true");
            md.set("hidden", "true");
            md.set("kidgame", "true");
            md.set("developer", "Me");
            md.set("sortname", "Columns 1");
            md.set("marquee", "./media/marquee.png");
        }
        let gui = gui_component::make(GuiScraperMulti::new(&searches(&s), false));
        window::push_gui(gui.clone());
        assert!(gui.borrow().is_processing());
        assert_eq!(
            gui.borrow().progress_texts(),
            (
                "MEGADRIVE".to_owned(),
                "GAME 1 OF 2 - COLUMNS.ZIP".to_owned()
            )
        );
        // the results are not focusable in automatic mode: only STOP
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert!(
            gui.borrow_mut()
                .get_help_prompts()
                .contains(&p("a", "stop (progress saved)"))
        );

        update_until(|| msg_text().is_some());
        assert_eq!(msg_text().unwrap(), "2 GAMES SUCCESSFULLY SCRAPED!");
        assert!(!gui.borrow().is_processing());
        assert_eq!(gui.borrow().totals(), (2, 0));
        assert_eq!(gui.borrow().progress_texts().1, "GAME 2 OF 2 - SONIC.ZIP");
        for g in &s.games {
            let md = g.metadata.borrow();
            assert_eq!(md.get("name"), "Sonic The Hedgehog");
            assert!(md.get("image").ends_with("-image.png"));
        }
        // ES bug fixed: the user's flags and the statistics are kept
        {
            let md = s.games[0].metadata.borrow();
            assert_eq!(md.get("playcount"), "3");
            assert_eq!(md.get("lastplayed"), "20201024T201500");
            assert_eq!(md.get("favorite"), "true");
            assert_eq!(md.get("hidden"), "true");
            assert_eq!(md.get("kidgame"), "true");
            // ES bug fixed: the user's sort name is kept
            assert_eq!(md.get("sortname"), "Columns 1");
            // replaced by the result's, media paths included (as in ES)
            assert_ne!(md.get("developer"), "Me");
            assert_ne!(md.get("marquee"), "./media/marquee.png");
        }
        assert_eq!(s.games[1].metadata.borrow().get("playcount"), "0");
        let gamelist =
            std::fs::read_to_string(format!("{}/megadrive/gamelist.xml", fx.roms)).unwrap();
        assert_eq!(
            gamelist.matches("<name>Sonic The Hedgehog</name>").count(),
            2
        );

        // OK closes everything; the views are reloaded
        drop(gui);
        test_util::ext::take_log();
        test_util::press(&test_util::keyboard(), A);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert_eq!(test_util::ext::take_log(), ["reload megadrive"]);
        test_api_url::set(None);
    }

    #[test]
    fn automatic_scraping_skips_games_without_results() {
        let fx = Fixture::new();
        let s = setup(&fx, false);
        let gui = gui_component::make(GuiScraperMulti::new(&searches(&s), false));
        window::push_gui(gui.clone());
        update_until(|| msg_text().is_some());
        assert_eq!(msg_text().unwrap(), "NO GAMES WERE SCRAPED.");
        assert_eq!(gui.borrow().totals(), (0, 2));
        assert_eq!(s.api.requests().len(), 2);
        test_api_url::set(None);
    }

    #[test]
    fn approving_results_with_accept_skip_and_stop() {
        let fx = Fixture::new();
        let s = setup(&fx, true);
        let cfg = test_util::keyboard();

        // accept the first game's result, skip the second one
        let gui = gui_component::make(GuiScraperMulti::new(&searches(&s), true));
        window::push_gui(gui.clone());
        let comp = gui.borrow().search_comp().clone();
        assert_eq!(
            comp.borrow().get_search_type(),
            SearchType::AlwaysAcceptMatchingCrc
        );
        update_until(|| comp.borrow().result_list().borrow().size() == 1);
        test_util::press(&cfg, A);
        update_until(|| gui.borrow().totals() == (1, 0));
        assert_eq!(gui.borrow().progress_texts().1, "GAME 2 OF 2 - SONIC.ZIP");
        // the buttons: INPUT, SKIP, STOP
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        // the cursor is back on the results
        assert_eq!(gui.borrow().grid().borrow().cursor(), Vec2i::new(0, 3));
        assert_eq!(
            msg_text().unwrap(),
            "1 GAME SUCCESSFULLY SCRAPED!\n1 GAME SKIPPED."
        );
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 0);
        drop(gui);

        // STOP right away
        let gui = gui_component::make(GuiScraperMulti::new(&searches(&s), true));
        window::push_gui(gui.clone());
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(msg_text().unwrap(), "NO GAMES WERE SCRAPED.");
        assert!(!gui.borrow().is_processing());
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 0);
        test_api_url::set(None);
    }

    /// A `batocera` menu theme: the title, system and subtitle take the
    /// menu theme's fonts and colors and the `menuShader` shows under the
    /// frame, computed once. RetroPie themes: ES's.
    #[test]
    fn batocera_menu_theme_styles_the_multi_scraper() {
        use crate::core::components::test_util as core_util;
        let fx = Fixture::new();
        let s = setup(&fx, true);
        let rec = core_util::Recorder::install(1280, 720);
        core_util::use_blur_menu_theme(true);
        let mut gui = GuiScraperMulti::new(&searches(&s), true);
        assert_eq!(gui.title.borrow().get_color(), 0x101010FF);
        assert_eq!(gui.system.borrow().get_color(), 0x969696FF);
        assert_eq!(gui.subtitle.borrow().get_color(), 0x646464FF);
        let first = core_util::draw_over_flat(&rec, &mut gui);
        let layers = core_util::menu_shader_layers(&first);
        assert_eq!(layers.len(), 1);
        let texture = layers[0].texture.clone().unwrap();
        let again = core_util::draw_over_flat(&rec, &mut gui);
        assert!(Rc::ptr_eq(
            &texture,
            core_util::menu_shader_layers(&again)[0]
                .texture
                .as_ref()
                .unwrap()
        ));
        gui.state.finish();
        drop(gui);
        test_util::clear_stack();

        core_util::use_blur_menu_theme(false);
        let mut gui = GuiScraperMulti::new(&searches(&s), true);
        assert_eq!(gui.title.borrow().get_color(), 0x555555FF);
        assert_eq!(gui.subtitle.borrow().get_color(), 0x888888FF);
        let frame = core_util::draw_over_flat(&rec, &mut gui);
        assert!(core_util::menu_shader_layers(&frame).is_empty());
        gui.state.finish();
        drop(gui);
        test_util::clear_stack();
        test_api_url::set(None);
    }
}
