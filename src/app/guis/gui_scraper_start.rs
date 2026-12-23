//! Port of `es-app/src/guis/GuiScraperStart.{h,cpp}`, with Batocera's
//! scraper screen re-implemented from its behavior (features S24, S25,
//! S29 of the Batocera inventory) in ES's look.
//!
//! The starting point for a multi-game scrape: which games (all, those
//! missing any or all of the media the settings ask for, those not scraped
//! recently) of which systems (those the scraper knows, the system being
//! browsed first). SCRAPE NOW scrapes them in the background
//! (`threaded_scraper`); Batocera replaced ES's modal GuiScraperLog /
//! GuiScraperMulti with it.
//!
//! On a Batocera installation the SCRAPER entry of the main menu opens
//! Batocera 43.1's tabbed screen ([`open_batocera`]): SCRAPE (the scraper,
//! these filters and SCRAPE NOW), OPTIONS (which media, overwriting, the
//! manual search's engines) and ACCOUNTS. Elsewhere the SCRAPER menu is
//! ES's, with the OPTIONS and ACCOUNTS rows after ES's
//! ([`add_scraper_settings_rows`]: the menu keeps ES's look, one list), and
//! its SCRAPE NOW entry opens [`GuiScraperStart`].
//!
//! The members the button and message box callbacks use (`this` in ES)
//! are shared with them through `State`; `delete this` is
//! [`window::remove_gui`] (Batocera's screen: `close()`).
//!
//! # Cost
//!
//! Building the list of games reads the media folders of the chosen
//! systems once each (one `readdir` per folder, then the answers come
//! from that listing) on the background worker of the busy popup, never
//! on the UI thread; the date filter is in memory. Nothing runs before
//! SCRAPE NOW.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::{FileDataRef, FileType};
use crate::app::guis::gui_loading::{GuiLoading, GuiLoadingHandler};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::platform_id::PlatformId;
use crate::app::scrapers::scraper::{
    self, Scraper, ScraperMediaSource, ScraperSearchParams, get_scraper_list, has_any_media,
    has_missing_media,
};
use crate::app::scrapers::threaded_scraper::{self, ScrapeSearch};
use crate::app::scrapers::{hfs_db_scraper, libretro_scraper, mister_artwork_scraper};
use crate::app::system_data::{self, SystemDataRef};
use crate::core::components::menu_component::{MenuComponent, menu_position};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::{n_, tr};
use crate::core::utils::{file_system_util, string_util, time_util};
use crate::core::{settings, window};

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

/// GAMES TO SCRAPE FOR (`ScraperMediaFilter`): all games.
pub const FILTER_ALL: i32 = 0;
/// The games missing any of the media the settings ask for.
pub const FILTER_MISSING_ANY_MEDIA: i32 = 1;
/// The games missing all of them.
pub const FILTER_MISSING_ALL_MEDIA: i32 = 2;

/// IGNORE RECENTLY SCRAPED GAMES (`RecentlyScrappedFilter`): the label and
/// the number of days of each choice (0: no).
pub const RECENTLY_SCRAPED: [(&str, i64); 7] = [
    (n_("NO"), 0),
    (n_("LAST DAY"), 1),
    (n_("LAST WEEK"), 7),
    (n_("LAST 15 DAYS"), 15),
    (n_("LAST MONTH"), 31),
    (n_("LAST 3 MONTHS"), 90),
    (n_("LAST YEAR"), 365),
];

/// The system being browsed (`ViewController` state: a game list, and in
/// a group, the system of the selected game), if any.
#[cfg(not(test))]
fn current_system_name() -> Option<String> {
    use crate::app::views::view_controller::{self, ViewMode};

    let state = view_controller::get().get_state();
    if state.viewing != ViewMode::GameList {
        return None;
    }
    let mut system = state.get_system();
    if system.is_group_system() {
        let view = view_controller::get().get_game_list_view(&system);
        let cursor = view.borrow_mut().get_cursor();
        system = cursor.get_source_file_data().get_system();
    }
    Some(system.get_name().to_owned())
}

#[cfg(test)]
thread_local! {
    static CURRENT_SYSTEM: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[cfg(test)]
fn current_system_name() -> Option<String> {
    CURRENT_SYSTEM.with(|c| c.borrow().clone())
}

/// The members the callbacks reach through `this`.
struct State {
    /// `delete this` (ES) or `close()` (Batocera's tabbed screen).
    close: Rc<dyn Fn()>,
    filters: Rc<RefCell<OptionListComponent<i32>>>,
    date_filters: Rc<RefCell<OptionListComponent<i64>>>,
    systems: Rc<RefCell<OptionListComponent<SystemDataRef>>>,
}

/// A game the filters keep, and the media paths its media filter checks.
pub(crate) struct Candidate {
    system: SystemDataRef,
    game: FileDataRef,
}

impl State {
    /// Saves the filters (Batocera's save function).
    fn save(&self) {
        let media = self.filters.borrow().get_selected();
        let days = self.date_filters.borrow().get_selected();
        let index = RECENTLY_SCRAPED
            .iter()
            .position(|(_, d)| *d == days)
            .unwrap_or(0) as i32;
        let mut changed = false;
        if settings::get_int("ScraperMediaFilter") != media {
            settings::set_int("ScraperMediaFilter", media);
            changed = true;
        }
        if settings::get_int("RecentlyScrappedFilter") != index {
            settings::set_int("RecentlyScrappedFilter", index);
            changed = true;
        }
        if changed {
            settings::save_file();
        }
    }

    /// `pressedStart`.
    fn pressed_start(self: &Rc<Self>) {
        let sys = self.systems.borrow().get_selected_objects();
        for it in &sys {
            if it.get_platform_ids().is_empty() {
                let this = self.clone();
                window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                    tr(
                        "WARNING: SOME OF YOUR SELECTED SYSTEMS DO NOT HAVE A PLATFORM SET. RESULTS MAY BE FOR DIFFERENT SYSTEMS!\nCONTINUE ANYWAY?",
                    ),
                    move || this.start(),
                )));
                return;
            }
        }

        self.start();
    }

    /// `start`.
    fn start(&self) {
        self.save();

        if threaded_scraper::is_running() {
            window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                tr("SCRAPING IS RUNNING. DO YOU WANT TO STOP IT?"),
                threaded_scraper::stop,
            )));
            return;
        }

        let Some(scraper) = Scraper::get("") else {
            window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "CONFIGURED SCRAPER IS NO LONGER AVAILABLE.\nPLEASE CHANGE THE SCRAPING SOURCE IN THE SETTINGS.",
            ))));
            return;
        };

        let systems = self.systems.borrow().get_selected_objects();
        let media_filter = self.filters.borrow().get_selected();
        let days = self.date_filters.borrow().get_selected();
        let (candidates, selection) = prepare(&systems, scraper, days, media_filter);

        let close = self.close.clone();
        let callback = Box::new(move |selected: Vec<usize>| {
            if selected.is_empty() {
                window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                    "NO GAMES FIT THAT CRITERIA.",
                ))));
                return;
            }
            start_selected(&candidates, selected, media_filter);
            // delete this
            close();
        });

        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            move |handler: &dyn GuiLoadingHandler| selection.run(handler),
            Some(callback),
        )));
    }
}

/// The media paths of a game the media filter checks, by metadata key.
type MediaPaths = Vec<(&'static str, String)>;

/// The media filter of a run, to apply off the UI thread.
pub(crate) struct Selection {
    keys: Vec<&'static str>,
    folders: Vec<String>,
    media_filter: i32,
    checks: Vec<MediaPaths>,
}

impl Selection {
    /// The candidates to scrape, by index (reads the media folders).
    pub(crate) fn run(&self, handler: &dyn GuiLoadingHandler) -> Vec<usize> {
        select_by_media(
            &self.keys,
            &self.folders,
            self.media_filter,
            &self.checks,
            handler,
        )
    }
}

/// The games of `systems` a run may scrape, and the filter choosing among
/// them.
pub(crate) fn prepare(
    systems: &[SystemDataRef],
    scraper: &Scraper,
    days: i64,
    media_filter: i32,
) -> (Vec<Candidate>, Selection) {
    let (candidates, checks) = get_candidates(systems, scraper.name, days, media_filter);
    let folders = systems
        .iter()
        .flat_map(|s| {
            // (game drives: every storage folder of the system)
            s.get_system_env_data()
                .storage_roots()
                .iter()
                .flat_map(|root| {
                    ["images", "videos", "manuals", "magazines"].map(|f| format!("{root}/{f}"))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let selection = Selection {
        keys: scraper.wanted_media(),
        folders,
        media_filter,
        checks,
    };
    (candidates, selection)
}

/// [`prepare`] for one game, whatever media it has.
pub(crate) fn prepare_game(game: &FileDataRef, scraper: &Scraper) -> (Vec<Candidate>, Selection) {
    let game = game.get_source_file_data();
    let selection = Selection {
        keys: scraper.wanted_media(),
        folders: Vec::new(),
        media_filter: FILTER_ALL,
        checks: vec![MediaPaths::new()],
    };
    let candidate = Candidate {
        system: game.get_system(),
        game,
    };
    (vec![candidate], selection)
}

/// Scrapes the `selected` candidates in the background.
pub(crate) fn start_selected(candidates: &[Candidate], selected: Vec<usize>, media_filter: i32) {
    // mOverwriteMedias: the "missing any media" games keep theirs
    let overwrite_medias = media_filter != FILTER_MISSING_ANY_MEDIA;
    let searches = selected
        .into_iter()
        .map(|i| ScrapeSearch {
            params: ScraperSearchParams {
                system: candidates[i].system.clone(),
                game: candidates[i].game.clone(),
                name_override: String::new(),
                is_manual_scrape: false,
            },
            overwrite_medias,
        })
        .collect();
    threaded_scraper::start(searches);
}

/// The games of `systems` the date filter keeps (`days` 0: all), with
/// the paths of their media for the media filter (copied: the media
/// checks run on another thread).
fn get_candidates(
    systems: &[SystemDataRef],
    scraper: &str,
    days: i64,
    media_filter: i32,
) -> (Vec<Candidate>, Vec<MediaPaths>) {
    let now = time_util::now();
    let mut candidates = Vec::new();
    let mut checks = Vec::new();
    for system in systems {
        let games = system
            .get_root_folder()
            .get_files_recursive(FileType::Game.mask(), false);
        for game in games {
            // (a game to download is described by its server)
            if game.is_remote() {
                continue;
            }
            let md = game.metadata.borrow();
            // isOlderThan
            if days > 0 {
                let recent = md
                    .get_scrape_date(scraper)
                    .is_some_and(|date| date > now - days * 86400);
                if recent {
                    continue;
                }
            }
            let media = if media_filter == FILTER_ALL {
                Vec::new()
            } else {
                crate::app::scrapers::scraper::MEDIA_KINDS
                    .iter()
                    .filter_map(|k| {
                        let value = md.get_opt(k.key).unwrap_or("");
                        (!value.is_empty()).then(|| (k.key, value.to_owned()))
                    })
                    .collect()
            };
            drop(md);
            checks.push(media);
            candidates.push(Candidate {
                system: system.clone(),
                game,
            });
        }
    }
    (candidates, checks)
}

/// The candidates the media filter keeps (on the busy popup's worker):
/// the media folders are listed once, then each game's media are checked.
fn select_by_media(
    keys: &[&'static str],
    folders: &[String],
    media_filter: i32,
    checks: &[MediaPaths],
    handler: &dyn GuiLoadingHandler,
) -> Vec<usize> {
    if media_filter == FILTER_ALL {
        return (0..checks.len()).collect();
    }
    for folder in folders {
        file_system_util::warm_directory_cache(folder);
    }

    let mut selected = Vec::new();
    for (i, media) in checks.iter().enumerate() {
        if i % 256 == 0 && !checks.is_empty() {
            handler.set_text(&format!(
                "{} {}%",
                tr("PLEASE WAIT"),
                i * 100 / checks.len()
            ));
        }
        let get = |key: &str| {
            media
                .iter()
                .find(|(k, _)| *k == key)
                .map_or_else(String::new, |(_, v)| v.clone())
        };
        let keep = if media_filter == FILTER_MISSING_ALL_MEDIA {
            !has_any_media(keys, &get)
        } else {
            has_missing_media(keys, &get)
        };
        if keep {
            selected.push(i);
        }
    }
    selected
}

/// GAMES TO SCRAPE FOR, on the `ScraperMediaFilter` choice (missing any
/// media when it is out of range).
fn media_filter_list() -> Rc<RefCell<OptionListComponent<i32>>> {
    let mut media_idx = settings::get_int("ScraperMediaFilter");
    if !(0..=2).contains(&media_idx) {
        media_idx = FILTER_MISSING_ANY_MEDIA;
    }
    let filters = OptionListComponent::<i32>::new(tr("GAMES TO SCRAPE FOR"), false);
    {
        let mut f = filters.borrow_mut();
        f.add(tr("ALL"), FILTER_ALL, media_idx == FILTER_ALL);
        f.add(
            tr("GAMES MISSING ANY MEDIA"),
            FILTER_MISSING_ANY_MEDIA,
            media_idx == FILTER_MISSING_ANY_MEDIA,
        );
        f.add(
            tr("GAMES MISSING ALL MEDIA"),
            FILTER_MISSING_ALL_MEDIA,
            media_idx == FILTER_MISSING_ALL_MEDIA,
        );
    }
    filters
}

/// IGNORE RECENTLY SCRAPED GAMES, on the `RecentlyScrappedFilter` choice
/// (the last 15 days when it is out of range).
fn date_filter_list() -> Rc<RefCell<OptionListComponent<i64>>> {
    let mut idx = settings::get_int("RecentlyScrappedFilter");
    if !(0..=6).contains(&idx) {
        idx = 3;
    }
    let date_filters = OptionListComponent::<i64>::new(tr("IGNORE RECENTLY SCRAPED GAMES"), false);
    for (i, (label, days)) in RECENTLY_SCRAPED.iter().enumerate() {
        date_filters
            .borrow_mut()
            .add(tr(label), *days, i as i32 == idx);
    }
    date_filters
}

/// SYSTEMS INCLUDED: the systems `scraper` knows; the one being browsed,
/// else all those with a platform, selected.
fn systems_list(scraper: Option<&Scraper>) -> Rc<RefCell<OptionListComponent<SystemDataRef>>> {
    let current = current_system_name();
    let systems = OptionListComponent::<SystemDataRef>::new(tr("SYSTEMS INCLUDED"), true);
    for it in system_data::system_vector() {
        let known = scraper.is_none_or(|s| s.is_supported_platform(&it));
        if it.is_game_system()
            && !it.is_collection()
            && !it.has_platform_id(PlatformId::PlatformIgnore)
            && known
        {
            let has_platforms = !it.get_platform_ids().is_empty();
            let selected = match &current {
                None => has_platforms,
                Some(name) => it.get_name() == name && has_platforms,
            };
            systems
                .borrow_mut()
                .add(it.get_full_name(), it.clone(), selected);
        }
    }
    systems
}

/// `class GuiScraperStart`.
pub struct GuiScraperStart {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,

    state: Rc<State>,
}

impl GuiScraperStart {
    /// `GuiScraperStart(Window*)`: Batocera's SCRAPE page.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(MenuComponent::new(tr("SCRAPE NOW")));
        base.add_child(menu.clone());

        let scraper = Scraper::get("");

        let filters = media_filter_list();
        menu.borrow_mut()
            .add_with_label(tr("GAMES TO SCRAPE FOR"), filters.clone(), false, true);
        let date_filters = date_filter_list();
        menu.borrow_mut().add_with_label(
            tr("IGNORE RECENTLY SCRAPED GAMES"),
            date_filters.clone(),
            false,
            true,
        );
        let systems = systems_list(scraper);
        menu.borrow_mut()
            .add_with_label(tr("SYSTEMS INCLUDED"), systems.clone(), false, true);

        let state = Rc::new(State {
            close: Rc::new(move || window::remove_gui(id)),
            filters,
            date_filters,
            systems,
        });

        let start_state = state.clone();
        menu.borrow_mut()
            .add_button(tr("START"), "start", move || start_state.pressed_start());
        let back_state = state.clone();
        menu.borrow_mut().add_button(tr("BACK"), "back", move || {
            back_state.save();
            window::remove_gui(id);
        });

        // Batocera: centered when menus are full screen
        let pos = menu_position(menu.borrow().get_size());
        menu.borrow_mut().set_position(pos.x, pos.y, 0.0);

        Self { base, menu, state }
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }

    /// The names of the systems offered, and whether each is selected.
    #[cfg(test)]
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
        if self.base.input_children(config, input) {
            return true;
        }

        if input.value != 0 && config.is_mapped_to(crate::core::input_config::button_back(), input)
        {
            self.state.save();
            // delete this
            window::remove_gui(self.id());
            return true;
        }

        if config.is_mapped_to("start", input) && input.value != 0 {
            self.state.save();
            // close everything
            close_all_above_view_controller();
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();
        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "back".to_owned(),
        ));
        prompts.push(("start".to_owned(), "close".to_owned()));
        prompts
    }
}

/// The SCRAPER menu's Batocera rows off a Batocera installation
/// (`menu_stubs::scraper_settings_rows`): Batocera's OPTIONS tab (which
/// picture goes to the image, the box and the logo, the preferred region,
/// overwriting, the extra media, the engines of the manual search) and
/// ACCOUNTS tab (the user's ScreenScraper account and IGDB application,
/// plus the HfsDB account the HfsDB engine needs here), for the
/// configured scraper, after ES's rows: the menu keeps ES's look (one
/// list). ES's SCRAPE RATINGS row stands for Batocera's COMMUNITY RATING.
/// On a Batocera installation the SCRAPER entry opens Batocera's tabbed
/// screen instead ([`open_batocera`]).
///
/// The rows follow the scraper configured when the menu opens (Batocera
/// rebuilds its OPTIONS tab when it is shown again).
pub fn add_scraper_settings_rows(s: &mut GuiSettings) {
    if Scraper::get("").is_none() {
        return;
    }
    add_options_rows(s, false);
    add_accounts_rows(s);
}

/// Batocera's `loadSettingsPage` rows for the configured scraper; with
/// `community_rating`, its COMMUNITY RATING switch (the ES menu has SCRAPE
/// RATINGS).
fn add_options_rows(s: &mut GuiSettings, community_rating: bool) {
    let Some(scrap) = Scraper::get("") else {
        return;
    };
    let supports = |m: ScraperMediaSource| scrap.is_media_supported(m);
    use ScraperMediaSource as M;

    // Image source : <image> tag
    let mut image_source = None;
    if [
        M::Screenshot,
        M::Box2d,
        M::Box3d,
        M::Mix,
        M::FanArt,
        M::TitleShot,
    ]
    .into_iter()
    .any(supports)
    {
        let mut values: Vec<(&str, &str)> = Vec::new();
        if supports(M::Screenshot) {
            values.push((tr("SCREENSHOT"), "ss"));
        }
        if supports(M::TitleShot) {
            values.push((tr("TITLE SCREENSHOT"), "sstitle"));
        }
        if supports(M::Mix) {
            values.push((tr("MIX V1"), "mixrbv1"));
            values.push((tr("MIX V2"), "mixrbv2"));
        }
        if supports(M::Box2d) {
            values.push((tr("BOX 2D"), "box-2D"));
        }
        if supports(M::Box3d) {
            values.push((tr("BOX 3D"), "box-3D"));
        }
        if supports(M::FanArt) {
            values.push((tr("FAN ART"), "fanart"));
        }
        values.push((tr("NONE"), ""));
        image_source = Some(s.add_option_list(
            tr("IMAGE SOURCE"),
            "",
            &values,
            "ScrapperImageSrc",
            true,
            None,
        ));
    }

    // Box source : <thumbnail> tag
    if supports(M::Box2d) || supports(M::Box3d) {
        let mut values = vec![(tr("NONE"), "")];
        if supports(M::Box2d) {
            values.push((tr("BOX 2D"), "box-2D"));
        }
        if supports(M::Box3d) {
            values.push((tr("BOX 3D"), "box-3D"));
        }
        let thumb_source = s.add_option_list(
            tr("BOX SOURCE"),
            "",
            &values,
            "ScrapperThumbSrc",
            true,
            None,
        );
        // the box can't be the picture the image takes
        if let Some(image_source) = &image_source {
            let thumb = Rc::downgrade(&thumb_source);
            let (box_2d, box_3d) = (supports(M::Box2d), supports(M::Box3d));
            image_source
                .borrow_mut()
                .set_selected_changed_callback(Some(Rc::new(move |value: &String| {
                    let Some(thumb) = thumb.upgrade() else {
                        return;
                    };
                    let mut thumb = thumb.borrow_mut();
                    for (supported, label, object) in [
                        (box_2d, tr("BOX 2D"), "box-2D"),
                        (box_3d, tr("BOX 3D"), "box-3D"),
                    ] {
                        if !supported {
                            continue;
                        }
                        if value == object {
                            thumb.remove(label);
                        } else if !thumb.names().any(|n| n == label) {
                            // (Batocera's `add` skips a name already there)
                            thumb.add(label, object.to_owned(), false);
                        }
                    }
                })));
        }
    }

    // Logo source : <marquee> tag
    if supports(M::Marquee) || supports(M::Wheel) || supports(M::WheelHd) {
        let mut values = vec![(tr("NONE"), "")];
        if supports(M::Wheel) {
            values.push((tr("HD WHEEL"), "wheel-hd"));
            values.push((tr("WHEEL"), "wheel"));
        }
        if supports(M::Marquee) {
            values.push((tr("MARQUEE"), "marquee"));
        }
        s.add_option_list(
            tr("LOGO SOURCE"),
            "",
            &values,
            "ScrapperLogoSrc",
            true,
            None,
        );
    }

    if supports(M::Region) {
        s.add_option_list(
            tr("PREFERED REGION"),
            "",
            &[
                (tr("AUTO"), ""),
                (tr("EUROPE"), "eu"),
                (tr("USA"), "us"),
                (tr("JAPAN"), "jp"),
                (tr("WORLD"), "wor"),
            ],
            "ScraperRegion",
            true,
            None,
        );
    }

    s.add_switch(tr("OVERWRITE NAMES"), "", "ScrapeNames", true, None);
    s.add_switch(
        tr("OVERWRITE DESCRIPTIONS"),
        "",
        "ScrapeDescription",
        true,
        None,
    );
    s.add_switch(tr("OVERWRITE MEDIAS"), "", "ScrapeOverWrite", true, None);

    s.add_group(tr("SCRAPE FOR"));
    let switches = [
        (M::ShortTitle, tr("SHORT NAME"), "ScrapeShortTitle"),
        (M::Ratings, tr("COMMUNITY RATING"), "ScrapeRatings"),
        (M::Video, tr("VIDEO"), "ScrapeVideos"),
        (M::FanArt, tr("FANART"), "ScrapeFanart"),
        (M::Bezel169, tr("BEZEL (16:9)"), "ScrapeBezel"),
        (M::BoxBack, tr("BOX BACKSIDE"), "ScrapeBoxBack"),
        (M::Map, tr("MAP"), "ScrapeMap"),
        (M::Manual, tr("MANUAL"), "ScrapeManual"),
        (M::PadToKey, tr("PADTOKEY SETTINGS"), "ScrapePadToKey"),
    ];
    for (media, title, setting) in switches {
        if media == M::Ratings && !community_rating {
            continue;
        }
        if supports(media) {
            s.add_switch(title, "", setting, true, None);
        }
    }
    s.remove_last_row_if_group();

    add_manual_scrape_rows(s);

    add_local_database_rows(s, scrap);
}

/// MANUAL SCRAPE: INCLUDED SCRAPERS (Batocera's; MiSTerStation: Libretro
/// only when chosen, `scraper::in_manual_search`).
fn add_manual_scrape_rows(s: &mut GuiSettings) {
    s.add_group(tr("MANUAL SCRAPE"));
    let scraper_list = OptionListComponent::<String>::new(tr("INCLUDED SCRAPERS"), true);
    // MiSTerStation: Libretro only when chosen (`scraper::in_manual_search`)
    let shown: Vec<(String, bool)> = get_scraper_list()
        .into_iter()
        .map(|engine| {
            let included = scraper::in_manual_search(&engine);
            (engine, included)
        })
        .collect();
    for (engine, included) in &shown {
        scraper_list
            .borrow_mut()
            .add(engine, engine.clone(), *included);
    }
    s.add_with_label(tr("INCLUDED SCRAPERS"), scraper_list.clone());
    s.add_save_func(move || {
        let names = scraper_list.borrow().get_selected_objects();
        let rows: Vec<(String, bool, bool)> = shown
            .iter()
            .map(|(engine, was)| (engine.clone(), *was, names.contains(engine)))
            .collect();
        let (disabled, enabled) = scraper::manual_scrapers_to_save(
            &rows,
            &settings::get_string(scraper::DISABLED_MANUAL_SCRAPERS),
            &settings::get_string(scraper::ENABLED_MANUAL_SCRAPERS),
        );
        settings::set_string(scraper::DISABLED_MANUAL_SCRAPERS, &disabled);
        settings::set_string(scraper::ENABLED_MANUAL_SCRAPERS, &enabled);
    });
}

/// MiSTerStation (Degauss parity): where the engines reading a database
/// of their own find it, and its installation or update (on request
/// only).
fn add_local_database_rows(s: &mut GuiSettings, scraper: &Scraper) {
    if scraper.name == mister_artwork_scraper::NAME {
        s.add_group(tr("MISTER ARTWORK"));
        s.add_input_text_config_row(
            tr("DATABASE FOLDER"),
            mister_artwork_scraper::FOLDER_SETTING,
            false,
            true,
            None,
        );
        #[cfg(feature = "mister-system")]
        if crate::app::mister::framebuffer::is_mister() {
            s.add_entry(
                tr("INSTALL OR UPDATE THE DATABASES"),
                true,
                Some(Rc::new(|| {
                    crate::app::guis::mister::artwork_databases::open(std::sync::Arc::new(
                        crate::app::guis::mister::updates::SystemUpdates::default(),
                    ));
                })),
                false,
                false,
            );
        }
    } else if scraper.name == libretro_scraper::NAME {
        s.add_group(tr("LIBRETRO"));
        s.add_input_text_config_row(
            tr("LOCAL MIRROR"),
            libretro_scraper::MIRROR_SETTING,
            false,
            true,
            None,
        );
        s.add_entry(
            tr("UPDATE THE DATABASES"),
            false,
            Some(Rc::new(update_libretro_databases)),
            false,
            false,
        );
    }
}

/// UPDATE THE DATABASES (Libretro): downloads again the databases saved,
/// under the busy popup, then says how it went.
fn update_libretro_databases() {
    let loading = GuiLoading::new(
        tr("UPDATING..."),
        |handler: &dyn GuiLoadingHandler| {
            libretro_scraper::update_databases(&|done, total| {
                handler.set_text(&format!("{} {}/{total}", tr("UPDATING..."), done + 1));
            })
        },
        Some(Box::new(|result: Result<usize, String>| {
            let text = match result {
                Ok(0) => tr("NO LIBRETRO DATABASE TO UPDATE: THEY ARE DOWNLOADED WHEN A SCRAPE NEEDS THEM, OR READ FROM THE LOCAL MIRROR.").to_owned(),
                Ok(n) => crate::core::locale::fmt(
                    crate::core::locale::ngettext(
                        "{} LIBRETRO DATABASE UPDATED.",
                        "{} LIBRETRO DATABASES UPDATED.",
                        n as u64,
                    ),
                    &[&n],
                ),
                Err(e) => crate::core::locale::fmt(
                    tr("THE LIBRETRO DATABASES COULD NOT BE UPDATED, THE SAVED ONES ARE KEPT:\n{}"),
                    &[&string_util::to_upper(&e)],
                ),
            };
            window::push_gui(gui_component::make(GuiMsgBox::new(&text)));
        })),
    );
    window::push_gui(gui_component::make(loading));
}

/// Batocera's `loadAccountsPage`: the ScreenScraper account, the IGDB
/// application, and (MiSTerStation) the user's own HfsDB account
/// (Batocera builds a developer login in).
fn add_accounts_rows(s: &mut GuiSettings) {
    s.add_group(tr("SCREENSCRAPER"));
    s.add_input_text_config_row(tr("USERNAME"), "ScreenScraperUser", false, true, None);
    s.add_input_text_config_row(tr("PASSWORD"), "ScreenScraperPass", true, true, None);

    s.add_group(tr("IGDB"));
    s.add_input_text_config_row(tr("CLIENT ID"), "IGDBClientID", false, true, None);
    s.add_input_text_config_row(tr("CLIENT SECRET"), "IGDBSecret", true, true, None);

    s.add_group(tr("HFSDB"));
    s.add_input_text_config_row(
        tr("USERNAME"),
        hfs_db_scraper::USER_SETTING,
        false,
        true,
        None,
    );
    s.add_input_text_config_row(
        tr("PASSWORD"),
        hfs_db_scraper::PASSWORD_SETTING,
        true,
        true,
        None,
    );
}

// Batocera's tabbed screen ---------------------------------------------------

/// The tabs of Batocera's scraper screen.
const TAB_SCRAPE: i32 = 0;
const TAB_OPTIONS: i32 = 1;
const TAB_ACCOUNTS: i32 = 2;

/// Batocera 43.1's `GuiScraperStart(window)`, the SCRAPER entry of the
/// main menu on a Batocera installation: a settings screen with three tabs
/// (SCRAPE, OPTIONS, ACCOUNTS), each rebuilt when it is shown
/// (`loadActivePage`); the settings are saved when a tab is left and when
/// the screen closes. The help bar shows only BACK and CLOSE, as
/// Batocera's.
pub fn open_batocera() {
    let mut s = GuiSettings::new_tabbed(tr("SCRAPER"));
    s.add_tab(tr("SCRAPE"), "", false);
    s.add_tab(tr("OPTIONS"), "", false);
    s.add_tab(tr("ACCOUNTS"), "", false);
    let id = s.id();
    // (runs after the event that changed the tab, when the screen is not
    // borrowed)
    s.set_on_tab_index_changed(move || with_screen(id, load_active_page));

    load_active_page(&mut s);

    s.on_finalize(settings::save_file);
    s.set_menu_help_prompts(false);

    // Batocera: centered when menus are full screen, else 15 % from the top
    let menu = s.menu().clone();
    let pos = menu_position(menu.borrow().get_size());
    menu.borrow_mut().set_position(pos.x, pos.y, 0.0);

    window::push_gui(gui_component::make(s));
}

/// Runs `f` on the scraper screen `id` if it is still open.
fn with_screen(id: ComponentId, f: fn(&mut GuiSettings)) {
    let Some(gui) = window::gui_stack()
        .into_iter()
        .find(|g| g.borrow().id() == id)
    else {
        return;
    };
    let mut gui = gui.borrow_mut();
    if let Some(s) = gui.as_any_mut().downcast_mut::<GuiSettings>() {
        f(s);
    }
}

/// `loadActivePage`: saves what the shown tab changed, then builds the
/// selected tab's rows, its buttons and BACK.
fn load_active_page(s: &mut GuiSettings) {
    s.save();
    s.clear_save_funcs();

    s.clear();
    s.clear_buttons();

    match s.get_tab_index() {
        TAB_SCRAPE => load_scrape_page(s),
        TAB_OPTIONS => load_settings_page(s),
        TAB_ACCOUNTS => add_accounts_rows(s),
        _ => {}
    }

    s.add_back_button();
}

/// `loadScrapPage`: SOURCE (SCRAPE FROM, saved as soon as it changes),
/// FILTERS (GAMES TO SCRAPE FOR, IGNORE RECENTLY SCRAPED GAMES, SYSTEMS
/// INCLUDED) and the SCRAPE NOW button.
fn load_scrape_page(s: &mut GuiSettings) {
    let mut scraper_name = settings::get_string("Scraper");

    // scrape from
    let scraper_list = OptionListComponent::<String>::new(tr("SCRAPING DATABASE"), false);

    // Select either the first entry of the one read from the settings, just in case the scraper from settings has vanished.
    for engine in get_scraper_list() {
        let selected = engine == scraper_name;
        scraper_list
            .borrow_mut()
            .add(&engine, engine.clone(), selected);
    }

    s.add_group(tr("SOURCE"));
    s.add_with_label(tr("SCRAPE FROM"), scraper_list.clone());

    {
        let mut list = scraper_list.borrow_mut();
        if !list.has_selection() && list.names().next().is_some() {
            list.select_first_item();
            scraper_name = list.get_selected();
        }
    }

    s.add_group(tr("FILTERS"));

    let scraper = Scraper::get(&scraper_name);

    let filters = media_filter_list();
    s.add_with_label(tr("GAMES TO SCRAPE FOR"), filters.clone());
    let date_filters = date_filter_list();
    s.add_with_label(tr("IGNORE RECENTLY SCRAPED GAMES"), date_filters.clone());
    let systems = systems_list(scraper);
    s.add_with_label(tr("SYSTEMS INCLUDED"), systems.clone());

    let state = Rc::new(State {
        close: s.close_handle(),
        filters,
        date_filters,
        systems,
    });
    let save_state = state.clone();
    s.add_save_func(move || save_state.save());

    s.clear_buttons();
    s.menu()
        .borrow_mut()
        .add_button(tr("SCRAPE NOW"), "start", move || state.pressed_start());

    scraper_list
        .borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(|value: &String| {
            settings::set_string("Scraper", value);
        })));
}

/// `loadSettingsPage`: SETTINGS, then the configured scraper's rows.
fn load_settings_page(s: &mut GuiSettings) {
    if Scraper::get("").is_none() {
        return;
    }
    s.add_group(tr("SETTINGS"));
    add_options_rows(s, true);
}

#[cfg(test)]
mod tests;
