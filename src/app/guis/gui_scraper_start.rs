//! Port of `es-app/src/guis/GuiScraperStart.{h,cpp}`.
//!
//! The starting point for a multi-game scrape.
//! Allows the user to set various parameters (to set filters, to set which
//! systems to scrape, to enable manual mode).
//! Generates a list of "searches" that will be carried out by
//! GuiScraperLog.
//!
//! The members the button and message box callbacks use (`this` in ES)
//! are shared with them through `State`; `delete this` is
//! [`window::remove_gui`].

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use crate::app::file_data::{FileDataRef, FileType};
use crate::app::guis::gui_scraper_multi::GuiScraperMulti;
use crate::app::platform_id::PlatformId;
use crate::app::scrapers::scraper::ScraperSearchParams;
use crate::app::system_data::{self, SystemDataRef};
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::renderer;
use crate::core::utils::string_util;
use crate::core::window;

/// `typedef std::function<bool(SystemData*, FileData*)> GameFilterFunc`.
pub type GameFilterFunc = Rc<dyn Fn(&SystemDataRef, &FileDataRef) -> bool>;

/// `while(window->peekGui() && window->peekGui() != ViewController::get())
/// delete window->peekGui();`: the `ViewController` is the bottom of the
/// window stack (`main` pushes it first), so everything above the bottom
/// GUI is closed.
fn close_all_above_view_controller() {
    let Some(bottom) = window::gui_stack().first().map(|g| g.borrow().id()) else {
        return;
    };
    while let Some(top) = window::peek_gui_id() {
        if top == bottom {
            break;
        }
        window::remove_gui(top);
    }
}

/// The members the callbacks reach through `this`.
struct State {
    id: ComponentId,
    filters: Rc<RefCell<OptionListComponent<GameFilterFunc>>>,
    systems: Rc<RefCell<OptionListComponent<SystemDataRef>>>,
    approve_results: Rc<RefCell<SwitchComponent>>,
}

impl State {
    /// `pressedStart`.
    fn pressed_start(self: &Rc<Self>) {
        let sys = self.systems.borrow().get_selected_objects();
        for it in &sys {
            if it.get_platform_ids().is_empty() {
                let this = self.clone();
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    &string_util::to_upper(
                        "Warning: some of your selected systems do not have a platform set. Results may be even more inaccurate than usual!\nContinue anyway?",
                    ),
                    "YES",
                    Some(Rc::new(move || this.start())),
                    "NO",
                    None,
                    "",
                    None,
                )));
                return;
            }
        }

        self.start();
    }

    /// `start`.
    fn start(&self) {
        let systems = self.systems.borrow().get_selected_objects();
        let selector = self.filters.borrow().get_selected();
        let searches = get_searches(&systems, &selector);

        if searches.is_empty() {
            window::push_gui(gui_component::make(GuiMsgBox::new(
                "NO GAMES FIT THAT CRITERIA.",
            )));
        } else {
            let approve = self.approve_results.borrow().get_state();
            let gsm = GuiScraperMulti::new(&searches, approve);
            window::push_gui(gui_component::make(gsm));
            // delete this
            window::remove_gui(self.id);
        }
    }
}

/// `getSearches(systems, selector)`.
fn get_searches(
    systems: &[SystemDataRef],
    selector: &GameFilterFunc,
) -> VecDeque<ScraperSearchParams> {
    let mut queue = VecDeque::new();
    for sys in systems {
        let games = sys
            .get_root_folder()
            .get_files_recursive(FileType::Game.mask(), false);
        for game in &games {
            if selector(sys, game) {
                queue.push_back(ScraperSearchParams {
                    game: game.clone(),
                    system: sys.clone(),
                    name_override: String::new(),
                });
            }
        }
    }

    queue
}

/// `class GuiScraperStart`.
pub struct GuiScraperStart {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,

    state: Rc<State>,
}

impl GuiScraperStart {
    /// `GuiScraperStart(Window*)`.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(MenuComponent::new("SCRAPE NOW"));
        base.add_child(menu.clone());

        // add filters (with first one selected)
        let filters = OptionListComponent::<GameFilterFunc>::new("SCRAPE THESE GAMES", false);
        {
            let mut f = filters.borrow_mut();
            f.add(
                "All Games",
                Rc::new(|_: &SystemDataRef, _: &FileDataRef| -> bool { true }),
                false,
            );
            f.add(
                "Only missing image",
                Rc::new(|_: &SystemDataRef, g: &FileDataRef| -> bool {
                    g.metadata.borrow().get("image").is_empty()
                }),
                true,
            );
        }
        menu.borrow_mut()
            .add_with_label("Filter", filters.clone(), false, true);

        //add systems (all with a platformid specified selected)
        let systems = OptionListComponent::<SystemDataRef>::new("SCRAPE THESE SYSTEMS", true);
        for it in system_data::system_vector() {
            if !it.has_platform_id(PlatformId::PlatformIgnore) {
                let selected = !it.get_platform_ids().is_empty();
                systems
                    .borrow_mut()
                    .add(it.get_full_name(), it.clone(), selected);
            }
        }
        menu.borrow_mut()
            .add_with_label("Systems", systems.clone(), false, true);

        let approve_results = gui_component::make(SwitchComponent::new(false));
        approve_results.borrow_mut().set_state(true);
        menu.borrow_mut().add_with_label(
            "User decides on conflicts",
            approve_results.clone(),
            false,
            true,
        );

        let state = Rc::new(State {
            id,
            filters,
            systems,
            approve_results,
        });

        let start_state = state.clone();
        menu.borrow_mut()
            .add_button("START", "start", move || start_state.pressed_start());
        menu.borrow_mut()
            .add_button("BACK", "back", move || window::remove_gui(id));

        let menu_size = menu.borrow().get_size();
        menu.borrow_mut().set_position(
            (renderer::get_screen_width() as f32 - menu_size.x) / 2.0,
            renderer::get_screen_height() as f32 * 0.15,
            0.0,
        );

        Self { base, menu, state }
    }

    /// `mMenu`.
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// The names of the systems offered, and whether each is selected.
    pub fn systems(&self) -> Vec<(String, bool)> {
        let systems = self.state.systems.borrow();
        let selected = systems.get_selected_objects();
        systems
            .names()
            .map(|n| {
                (
                    n.to_owned(),
                    selected.iter().any(|s| s.get_full_name() == n),
                )
            })
            .collect()
    }

    /// `mApproveResults->getState()`.
    pub fn approve_results(&self) -> bool {
        self.state.approve_results.borrow().get_state()
    }
}

impl GuiComponent for GuiScraperStart {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }

        if input.value != 0 && config.is_mapped_to("b", input) {
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        if config.is_mapped_to("start", input) && input.value != 0 {
            // close everything
            close_all_above_view_controller();
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push(("b".to_owned(), "back".to_owned()));
        prompts.push(("start".to_owned(), "close".to_owned()));
        prompts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture, LEFT, RIGHT, START, UP};
    use crate::app::scrapers::scraper::test_util::TestServer;
    use crate::app::scrapers::screen_scraper::test_api_url;
    use crate::app::system_data::with_system_vector;
    use crate::core::components::i_list::IListComponent;
    use crate::core::gui_component::BasicComponent;

    fn top_msg() -> Option<String> {
        let top = window::peek_gui()?;
        let top = top.borrow();
        let msg = top.as_any().downcast_ref::<GuiMsgBox>()?;
        Some(msg.msg().borrow().text().to_owned())
    }

    fn top_is<T: 'static>() -> bool {
        window::peek_gui().is_some_and(|g| g.borrow().as_any().is::<T>())
    }

    /// Three systems: with a platform, without, and "ignore".
    fn systems(fx: &Fixture) -> Vec<SystemDataRef> {
        let systems = vec![
            fx.system(
                "nes",
                &[PlatformId::NintendoEntertainmentSystem],
                &["Zelda.nes", "Metroid.nes"],
            ),
            fx.system("homebrew", &[], &["Demo.nes"]),
            fx.system("tools", &[PlatformId::PlatformIgnore], &["Tool.nes"]),
        ];
        with_system_vector(|v| v.extend(systems.iter().cloned()));
        systems
    }

    fn open() -> Rc<RefCell<GuiScraperStart>> {
        // the ViewController's place
        window::push_gui(gui_component::make(BasicComponent::default()));
        let gui = gui_component::make(GuiScraperStart::new());
        window::push_gui(gui.clone());
        window::flush_deferred();
        gui
    }

    #[test]
    fn rows_and_defaults() {
        let fx = Fixture::new();
        systems(&fx);
        let gui = open();
        {
            let g = gui.borrow();
            // no "ignore" system; systems without platform unselected
            assert_eq!(
                g.systems(),
                [("NES".to_owned(), true), ("HOMEBREW".to_owned(), false)]
            );
            assert!(g.approve_results());
            let menu = g.menu().borrow();
            assert_eq!(menu.title().borrow().text(), "SCRAPE NOW");
            assert_eq!(menu.list().borrow().size(), 3);
            let buttons: Vec<String> = menu
                .buttons()
                .iter()
                .map(|b| b.borrow().get_text().to_owned())
                .collect();
            assert_eq!(buttons, ["START", "BACK"]);
            assert_eq!(
                g.state.filters.borrow().text().borrow().text(),
                "ONLY MISSING IMAGE"
            );
            let size = menu.get_size();
            assert_eq!(
                menu.get_position(),
                crate::core::math::Vec3::new((1280.0 - size.x) / 2.0, 720.0 * 0.15, 0.0)
            );
        }
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let prompts = gui.borrow_mut().get_help_prompts();
        assert_eq!(
            prompts[prompts.len() - 2..],
            [p("b", "back"), p("start", "close")]
        );

        // B closes
        let cfg = test_util::keyboard();
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
        drop(gui);

        // START closes everything above the bottom GUI (the ViewController)
        window::push_gui(gui_component::make(BasicComponent::default()));
        window::push_gui(gui_component::make(GuiScraperStart::new()));
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 3);
        test_util::press(&cfg, START);
        assert_eq!(window::get_gui_stack_size(), 1);
    }

    #[test]
    fn start_builds_the_searches_from_the_filter_and_systems() {
        let fx = Fixture::new();
        let server = TestServer::start(vec![]);
        test_api_url::set(Some(format!("{}/api2", server.base)));
        let systems = systems(&fx);
        let nes = systems[0].get_root_folder();
        test_util::child(nes, "Metroid")
            .metadata
            .borrow_mut()
            .set("image", "./images/metroid.png");
        test_util::child(nes, "Zelda")
            .metadata
            .borrow_mut()
            .set("image", "./images/zelda.png");
        let cfg = test_util::keyboard();

        // only missing image: nothing left in NES
        let _gui = open();
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A); // START
        assert_eq!(top_msg().unwrap(), "NO GAMES FIT THAT CRITERIA.");
        test_util::press(&cfg, A);
        assert!(top_is::<GuiScraperStart>());

        // all games: the scraper starts and this GUI closes
        test_util::press(&cfg, UP); // back to the list, on its last row
        test_util::press(&cfg, UP);
        test_util::press(&cfg, UP);
        test_util::press(&cfg, LEFT); // "All Games"
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 2);
        let multi = window::peek_gui().unwrap();
        let multi = multi.borrow();
        let multi = multi.as_any().downcast_ref::<GuiScraperMulti>().unwrap();
        assert_eq!(
            multi.progress_texts(),
            ("NES".to_owned(), "GAME 1 OF 2 - METROID.NES".to_owned())
        );
        test_api_url::set(None);
    }

    #[test]
    fn systems_without_platform_ask_first() {
        let fx = Fixture::new();
        let server = TestServer::start(vec![]);
        test_api_url::set(Some(format!("{}/api2", server.base)));
        systems(&fx);
        let cfg = test_util::keyboard();
        let gui = open();
        gui.borrow().state.systems.borrow_mut().select_all();

        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A); // START
        assert_eq!(
            top_msg().unwrap(),
            "WARNING: SOME OF YOUR SELECTED SYSTEMS DO NOT HAVE A PLATFORM SET. RESULTS MAY BE EVEN MORE INACCURATE THAN USUAL!\nCONTINUE ANYWAY?"
        );
        // NO
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert!(top_is::<GuiScraperStart>());

        // YES
        test_util::press(&cfg, A);
        test_util::press(&cfg, A);
        assert!(top_is::<GuiScraperMulti>());
        assert_eq!(window::get_gui_stack_size(), 2);
        test_api_url::set(None);
    }
}
