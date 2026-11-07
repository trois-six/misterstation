//! Port of `es-app/src/components/ScraperSearchComponent.{h,cpp}`.
//!
//! The scraper result browser: a list of results (or the first result
//! only, in automatic mode), the selected result's thumbnail, metadata and
//! description, a busy animation while searching, and the accept / skip /
//! cancel callbacks of the GUIs that host it (`GuiGameScraper`,
//! `GuiScraperMulti`).
//!
//! Ownership: ES always `make_shared`s it and its lambdas capture `this`;
//! [`ScraperSearchComponent::new`] returns the shared handle and the
//! component keeps a weak reference to itself for the callbacks that run
//! when it is not borrowed (message box buttons, the search popup).
//!
//! Two of ES's lambdas run while the component is being dispatched to (it
//! is borrowed): the result list's cursor callback (`updateInfoPane()`)
//! and the result rows' accept handlers (`returnResult(...)`). They record
//! what to do in shared cells, and the component does it as soon as the
//! list call that triggered them returns (right after `mResultList->clear()`,
//! after the children's `input` / `update`), which is where ES's inline
//! call would have finished: same order of effects.
//!
//! The accept, skip and cancel callbacks are called inline like in ES,
//! while the component is borrowed: a host that calls back into the
//! component from them (`GuiScraperMulti` starts the next search) must
//! defer that call.
//!
//! Batocera's additions, re-implemented from its behavior (features S21
//! and S31 of the Batocera inventory):
//!
//! * A manual search (`NEVER_AUTO_ACCEPT`) asks every scraper of INCLUDED
//!   SCRAPERS (`DisabledManualScrapers`) that knows the system, at once;
//!   the results of each are listed under its name as soon as it answers
//!   (A is refused until all have answered), BACK while searching keeps
//!   the results found so far and stops the slow ones. An engine that
//!   fails among several is left out (alone, its error is shown).
//! * Accepting a result downloads all its media, one after the other,
//!   the busy text naming the media being downloaded.
//! * A ScreenScraper search hashes the ROM (off the UI thread); the MD5 is
//!   kept in the game's metadata.
//!
//! Cost: one search per included engine (one HTTP request each, a hash
//! thread for ScreenScraper), only while the screen is open.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::components::rating_component::RatingComponent;
use crate::app::scrapers::scraper::{
    MDResolveHandle, Scraper, ScraperSearchHandle, ScraperSearchParams, ScraperSearchResult,
    is_valid_configured_scraper, resolve_meta_data_assets, scrapers, start_scraper_search,
};
use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};
use crate::core::components::busy_component::BusyComponent;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_grid::grid_flags::{
    BORDER_BOTTOM, BORDER_LEFT, BORDER_TOP, UpdateType,
};
use crate::core::components::component_list::{ComponentList, ComponentListRow};
use crate::core::components::date_time_edit_component::{DateTimeEditComponent, DisplayMode};
use crate::core::components::i_list::{CursorState, IListComponent};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::scrollable_container::ScrollableContainer;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentRef, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::http_req::{HttpReq, Status as HttpStatus};
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2i};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, DEFAULT_LINE_SPACING, FONT_PATH_LIGHT, FONT_PATH_REGULAR, Font,
};
use crate::core::settings;
use crate::core::utils::string_util;
use crate::core::window;

/// `ScraperSearchComponent::SearchType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchType {
    /// `ALWAYS_ACCEPT_FIRST_RESULT`
    AlwaysAcceptFirstResult,
    /// `ALWAYS_ACCEPT_MATCHING_CRC`
    AlwaysAcceptMatchingCrc,
    /// `NEVER_AUTO_ACCEPT`
    NeverAutoAccept,
}

/// `std::function<void(const ScraperSearchResult&)>`.
pub type AcceptCallback = Rc<dyn Fn(&ScraperSearchResult)>;

/// `std::function<void()>` (skip and cancel callbacks).
pub type Callback = Rc<dyn Fn()>;

/// `ScraperSearchComponent::MetaDataPair`: label-component pair.
struct MetaDataPair {
    first: Rc<RefCell<TextComponent>>,
    second: ComponentRef,
    resize: bool,
}

impl MetaDataPair {
    /// `MetaDataPair(f, s, r = true)`.
    fn new(first: Rc<RefCell<TextComponent>>, second: ComponentRef, resize: bool) -> Self {
        Self {
            first,
            second,
            resize,
        }
    }
}

/// `Font::get(FONT_SIZE_SMALL)` (Batocera: the menu theme's
/// `TextSmall.font`, the same font by default).
fn font_small() -> Rc<Font> {
    menu_theme().text_small_font()
}

/// `Font::get(FONT_SIZE_MEDIUM)` (Batocera: the menu theme's `Text.font`,
/// the same font by default).
fn font_medium() -> Rc<Font> {
    menu_theme().text_font()
}

/// `text->getFont()->getHeight()`.
fn font_height(text: &Rc<RefCell<TextComponent>>) -> f32 {
    text.borrow()
        .get_font()
        .map_or(0.0, |f| f.get_height(DEFAULT_LINE_SPACING))
}

/// Batocera's `ScraperSearch`: one engine's search of a manual search.
struct EngineSearch {
    name: String,
    /// `searchHandle`, until the engine answered.
    handle: Option<Box<ScraperSearchHandle>>,
    results: Vec<ScraperSearchResult>,
    error: String,
}

/// The engines of a search: with `multi_engine`, every registered engine
/// knowing the system and not excluded by `DisabledManualScrapers`
/// (Batocera's manual search), else (or when none) the configured one.
fn engine_names(params: &ScraperSearchParams, multi_engine: bool) -> Vec<String> {
    if multi_engine {
        let excluded = settings::get_string("DisabledManualScrapers");
        let excluded: Vec<&str> = excluded.split(';').collect();
        let names: Vec<String> = scrapers()
            .filter(|s| s.is_supported_platform(&params.system) && !excluded.contains(&s.name))
            .map(|s| s.name.to_owned())
            .collect();
        if !names.is_empty() {
            return names;
        }
    }
    vec![settings::get_string("Scraper")]
}

/// The `TextComponent` of a `BusyComponent` (its only text; RetroPie's
/// `BusyComponent` has no `setText`).
fn busy_text(busy: &BusyComponent) -> Option<ComponentRef> {
    fn walk(c: &ComponentRef) -> Option<ComponentRef> {
        let b = c.borrow();
        if b.as_any().is::<TextComponent>() {
            return Some(c.clone());
        }
        (0..b.base().get_child_count()).find_map(|i| walk(b.base().get_child(i)))
    }
    let base = busy.base();
    (0..base.get_child_count()).find_map(|i| walk(base.get_child(i)))
}

/// `a == b` on `std::shared_ptr`s of different static types.
fn same<T: ?Sized, U: ?Sized>(a: &Rc<RefCell<T>>, b: &Rc<RefCell<U>>) -> bool {
    std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
}

/// `class ScraperSearchComponent`.
pub struct ScraperSearchComponent {
    base: GuiComponentBase,

    grid: Rc<RefCell<ComponentGrid>>,

    result_name: Rc<RefCell<TextComponent>>,
    desc_container: Rc<RefCell<ScrollableContainer>>,
    result_desc: Rc<RefCell<TextComponent>>,
    result_thumbnail: Rc<RefCell<ImageComponent>>,
    result_list: Rc<RefCell<ComponentList>>,

    md_grid: Rc<RefCell<ComponentGrid>>,
    md_rating: Rc<RefCell<RatingComponent>>,
    md_release_date: Rc<RefCell<DateTimeEditComponent>>,
    md_developer: Rc<RefCell<TextComponent>>,
    md_publisher: Rc<RefCell<TextComponent>>,
    md_genre: Rc<RefCell<TextComponent>>,
    md_players: Rc<RefCell<TextComponent>>,

    md_pairs: Vec<MetaDataPair>,

    search_type: SearchType,
    /// `mLastSearch` (default-constructed, with null pointers, in ES until
    /// the first search).
    last_search: Option<ScraperSearchParams>,
    accept_callback: Option<AcceptCallback>,
    skip_callback: Option<Callback>,
    cancel_callback: Option<Callback>,
    block_accept: bool,

    /// Batocera's `mScrapEngines` (ES's `mSearchHandle` when alone).
    engines: Vec<EngineSearch>,
    md_resolve_handle: Option<Box<MDResolveHandle>>,
    scraper_results: Vec<ScraperSearchResult>,
    thumbnail_req: Option<HttpReq>,

    busy_anim: BusyComponent,

    /// Raised by the result list's cursor callback: `updateInfoPane()` is
    /// due (see the module docs).
    info_pane_pending: Rc<Cell<bool>>,
    /// Set by a result row's accept handler: `returnResult(mScraperResults.at(i))`
    /// is due.
    return_pending: Rc<Cell<Option<usize>>>,

    self_weak: Weak<RefCell<ScraperSearchComponent>>,
}

impl ScraperSearchComponent {
    /// `ScraperSearchComponent(window, type = NEVER_AUTO_ACCEPT)`, shared
    /// (see the module docs).
    pub fn new(search_type: SearchType) -> Rc<RefCell<Self>> {
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(4, 3)));
        let mut base = GuiComponentBase::new();
        base.add_child(grid.clone());

        // left spacer (empty component, needed for borders)
        grid.borrow_mut().set_entry_ex(
            gui_component::make(BasicComponent::default()),
            Vec2i::new(0, 0),
            false,
            false,
            Vec2i::new(1, 3),
            BORDER_TOP | BORDER_BOTTOM,
            UpdateType::Always,
        );

        // selected result name
        let result_name = gui_component::make(TextComponent::with_text(
            tr("Result name"),
            font_medium(),
            // Batocera: the menu theme's text color (ES's by default)
            menu_theme().text_color,
            Alignment::Left,
        ));

        // selected result thumbnail
        let result_thumbnail = gui_component::make(ImageComponent::new());
        // a linear texture in Batocera (its rendering only)
        result_thumbnail.borrow_mut().set_is_linear(true);
        grid.borrow_mut().set_entry_ex(
            result_thumbnail.clone(),
            Vec2i::new(1, 1),
            false,
            false,
            Vec2i::new(1, 1),
            0,
            UpdateType::Always,
        );

        // selected result desc + container
        let desc_container = gui_component::make(ScrollableContainer::new());
        let result_desc = gui_component::make(TextComponent::with_text(
            tr("Result desc"),
            font_small(),
            menu_theme().text_color,
            Alignment::Left,
        ));
        {
            let mut container = desc_container.borrow_mut();
            container.base_mut().add_child(result_desc.clone());
            container.set_auto_scroll(true);
        }

        // metadata
        let font = font_small(); // this gets replaced in onSizeChanged() so its just a placeholder
        // Batocera: the menu theme's text and small text colors
        let theme = menu_theme();
        let md_color = theme.text_color;
        let md_lbl_color = if theme.themed {
            theme.text_small_color
        } else {
            0x666666FF
        };
        let md_rating = gui_component::make(RatingComponent::new());
        let md_release_date = gui_component::make(DateTimeEditComponent::new(DisplayMode::Date));
        md_release_date.borrow_mut().set_color(md_color);
        let text = |s: &str, color| {
            gui_component::make(TextComponent::with_text(
                s,
                font.clone(),
                color,
                Alignment::Left,
            ))
        };
        let md_developer = text("", md_color);
        let md_publisher = text("", md_color);
        let md_genre = text("", md_color);
        let md_players = text("", md_color);

        let md_pairs = vec![
            MetaDataPair::new(text(tr("RATING:"), md_lbl_color), md_rating.clone(), false),
            MetaDataPair::new(
                text(tr("RELEASED:"), md_lbl_color),
                md_release_date.clone(),
                true,
            ),
            MetaDataPair::new(
                text(tr("DEVELOPER:"), md_lbl_color),
                md_developer.clone(),
                true,
            ),
            MetaDataPair::new(
                text(tr("PUBLISHER:"), md_lbl_color),
                md_publisher.clone(),
                true,
            ),
            MetaDataPair::new(text(tr("GENRE:"), md_lbl_color), md_genre.clone(), true),
            MetaDataPair::new(text(tr("PLAYERS:"), md_lbl_color), md_players.clone(), true),
        ];

        let md_grid = gui_component::make(ComponentGrid::new(Vec2i::new(
            2,
            md_pairs.len() as i32 * 2 - 1,
        )));
        {
            let mut g = md_grid.borrow_mut();
            let mut i = 0;
            for it in &md_pairs {
                g.set_entry(it.first.clone(), Vec2i::new(0, i), false, true);
                g.set_entry(it.second.clone(), Vec2i::new(1, i), false, it.resize);
                i += 2;
            }
        }

        grid.borrow_mut()
            .set_entry(md_grid.clone(), Vec2i::new(2, 1), false, false);

        // result list
        let result_list = ComponentList::new();
        let info_pane_pending = Rc::new(Cell::new(false));
        let pending = info_pane_pending.clone();
        result_list
            .borrow_mut()
            .set_cursor_changed_callback(Some(Rc::new(move |state: CursorState| {
                if state == CursorState::Stopped {
                    // updateInfoPane(), run by the component once the list
                    // call returns (see the module docs)
                    pending.set(true);
                }
            })));

        let this = Rc::new_cyclic(|self_weak| {
            RefCell::new(Self {
                base,
                grid,
                result_name,
                desc_container,
                result_desc,
                result_thumbnail,
                result_list,
                md_grid,
                md_rating,
                md_release_date,
                md_developer,
                md_publisher,
                md_genre,
                md_players,
                md_pairs,
                search_type,
                last_search: None,
                accept_callback: None,
                skip_callback: None,
                cancel_callback: None,
                block_accept: false,
                engines: Vec::new(),
                md_resolve_handle: None,
                scraper_results: Vec::new(),
                thumbnail_req: None,
                busy_anim: BusyComponent::new(),
                info_pane_pending,
                return_pending: Rc::new(Cell::new(None)),
                self_weak: self_weak.clone(),
            })
        });

        this.borrow_mut().update_view_style();
        this
    }

    /// `getSearchType`.
    pub fn get_search_type(&self) -> SearchType {
        self.search_type
    }

    /// `setAcceptCallback`: metadata assets will be resolved before calling
    /// the accept callback (e.g. `result.mdl`'s "image" is automatically
    /// downloaded and properly set).
    pub fn set_accept_callback(&mut self, accept_callback: Option<AcceptCallback>) {
        self.accept_callback = accept_callback;
    }

    /// `setSkipCallback`.
    pub fn set_skip_callback(&mut self, skip_callback: Option<Callback>) {
        self.skip_callback = skip_callback;
    }

    /// `setCancelCallback`.
    pub fn set_cancel_callback(&mut self, cancel_callback: Option<Callback>) {
        self.cancel_callback = cancel_callback;
    }

    /// Runs the `updateInfoPane()` the list's cursor callback asked for.
    fn run_pending_info_pane(&mut self) {
        if self.info_pane_pending.replace(false) {
            self.update_info_pane();
        }
    }

    /// Runs the `returnResult(...)` a result row's accept handler asked
    /// for.
    fn run_pending_return(&mut self) {
        if let Some(i) = self.return_pending.take() {
            let result = self.scraper_results[i].clone();
            self.return_result(result);
        }
    }

    /// `resizeMetadata`.
    fn resize_metadata(&mut self) {
        let (col_width, row_height) = {
            let grid = self.grid.borrow();
            (grid.get_col_width(2), grid.get_row_height(1))
        };
        self.md_grid.borrow_mut().set_size(col_width, row_height);
        let md_size = self.md_grid.borrow().get_size();
        if md_size.y > self.md_pairs.len() as f32 {
            let font_height = (md_size.y / self.md_pairs.len() as f32 * 0.8) as i32;
            // Batocera: the menu theme's small text for the labels, the
            // values and the description
            let themed_font = {
                let theme = menu_theme();
                theme.themed.then(|| theme.text_small_font())
            };
            let font_lbl = themed_font
                .clone()
                .unwrap_or_else(|| Font::get(font_height, FONT_PATH_REGULAR));
            let font_comp = themed_font
                .clone()
                .unwrap_or_else(|| Font::get(font_height, FONT_PATH_LIGHT));

            // update label fonts
            let mut max_lbl_width = 0.0;
            for it in &self.md_pairs {
                let mut first = it.first.borrow_mut();
                first.set_font(Some(font_lbl.clone()));
                first.set_size(0.0, 0.0);
                // ES quirk: compared with the width found so far, which
                // already includes the 6px padding
                if first.get_size().x > max_lbl_width {
                    max_lbl_width = first.get_size().x + 6.0;
                }
            }

            {
                let mut md_grid = self.md_grid.borrow_mut();
                for i in 0..self.md_pairs.len() as i32 {
                    md_grid.set_row_height_perc(
                        i * 2,
                        (font_lbl.get_letter_height() + 2.0) / md_size.y,
                        true,
                    );
                }
            }

            // update component fonts
            self.md_release_date
                .borrow_mut()
                .set_font(Some(font_comp.clone()));
            self.md_developer
                .borrow_mut()
                .set_font(Some(font_comp.clone()));
            self.md_publisher
                .borrow_mut()
                .set_font(Some(font_comp.clone()));
            self.md_genre.borrow_mut().set_font(Some(font_comp.clone()));
            self.md_players.borrow_mut().set_font(Some(font_comp));

            self.md_grid
                .borrow_mut()
                .set_col_width_perc(0, max_lbl_width / md_size.x, true);

            // rating is manually sized
            let col1 = self.md_grid.borrow().get_col_width(1);
            self.md_rating
                .borrow_mut()
                .set_size(col1, font_lbl.get_height(DEFAULT_LINE_SPACING) * 0.65);
            self.md_grid.borrow_mut().on_size_changed();

            // make result font follow label font
            self.result_desc.borrow_mut().set_font(Some(
                themed_font.unwrap_or_else(|| Font::get(font_height, FONT_PATH_REGULAR)),
            ));
        }
    }

    /// `updateViewStyle`.
    fn update_view_style(&mut self) {
        let mut grid = self.grid.borrow_mut();

        // unlink description and result list and result name
        // (ES quirk: removes mResultDesc, which is in the container, not
        // mDescContainer)
        grid.remove_entry(&(self.result_name.clone() as ComponentRef));
        grid.remove_entry(&(self.result_desc.clone() as ComponentRef));
        grid.remove_entry(&(self.result_list.clone() as ComponentRef));

        // add them back depending on search type
        if self.search_type == SearchType::AlwaysAcceptFirstResult {
            // show name
            grid.set_entry_ex(
                self.result_name.clone(),
                Vec2i::new(1, 0),
                false,
                true,
                Vec2i::new(2, 1),
                BORDER_TOP,
                UpdateType::Always,
            );

            // need a border on the bottom left
            grid.set_entry_ex(
                gui_component::make(BasicComponent::default()),
                Vec2i::new(0, 2),
                false,
                false,
                Vec2i::new(3, 1),
                BORDER_BOTTOM,
                UpdateType::Always,
            );

            // show description on the right
            grid.set_entry_ex(
                self.desc_container.clone(),
                Vec2i::new(3, 0),
                false,
                false,
                Vec2i::new(1, 3),
                BORDER_TOP | BORDER_BOTTOM,
                UpdateType::Always,
            );
        } else {
            // fake row where name would be
            grid.set_entry_ex(
                gui_component::make(BasicComponent::default()),
                Vec2i::new(1, 0),
                false,
                true,
                Vec2i::new(2, 1),
                BORDER_TOP,
                UpdateType::Always,
            );

            // show result list on the right
            grid.set_entry_ex(
                self.result_list.clone(),
                Vec2i::new(3, 0),
                true,
                true,
                Vec2i::new(1, 3),
                BORDER_LEFT | BORDER_TOP | BORDER_BOTTOM,
                UpdateType::Always,
            );

            // show description under image/info
            grid.set_entry_ex(
                self.desc_container.clone(),
                Vec2i::new(1, 2),
                false,
                false,
                Vec2i::new(2, 1),
                BORDER_BOTTOM,
                UpdateType::Always,
            );
        }
        drop(grid);
        let w = self.desc_container.borrow().get_size().x;
        self.result_desc.borrow_mut().set_size(w, 0.0); // make desc text wrap at edge of container
    }

    /// `search(params)`.
    pub fn search(&mut self, params: &ScraperSearchParams) {
        self.block_accept = true;

        self.result_list.borrow_mut().clear();
        // ES quirk: the cursor callback's updateInfoPane() runs here, with
        // the previous results: it may start a thumbnail request for the
        // previous first result, dropped right below
        self.run_pending_info_pane();
        self.scraper_results.clear();
        self.thumbnail_req = None;
        self.md_resolve_handle = None;
        self.update_info_pane();

        self.last_search = Some(params.clone());
        self.set_busy_text(tr("WORKING..."));

        let multi_engine = self.search_type == SearchType::NeverAutoAccept;
        let names = engine_names(params, multi_engine);
        let several = names.len() > 1;
        self.engines = names
            .into_iter()
            .map(|name| {
                let handle = match Scraper::get(&name) {
                    Some(scraper) if several => scraper.search_params(params),
                    _ => start_scraper_search(params),
                };
                EngineSearch {
                    name,
                    handle: Some(handle),
                    results: Vec::new(),
                    error: String::new(),
                }
            })
            .collect();
    }

    /// `stop`.
    pub fn stop(&mut self) {
        self.thumbnail_req = None;
        for engine in &mut self.engines {
            engine.handle = None;
        }
        self.md_resolve_handle = None;
        self.block_accept = false;
    }

    /// `mBusyAnim.setText(text)`, when it changes.
    fn set_busy_text(&mut self, text: &str) {
        let Some(label) = busy_text(&self.busy_anim) else {
            return;
        };
        {
            let mut label = label.borrow_mut();
            let Some(label) = label.as_any_mut().downcast_mut::<TextComponent>() else {
                return;
            };
            if label.text() == text {
                return;
            }
            label.set_text(text);
        }
        let size = self.base.size();
        self.busy_anim.set_size_v(size);
    }

    /// Whether an engine is still searching.
    fn is_searching(&self) -> bool {
        self.engines.iter().any(|e| e.handle.is_some())
    }

    /// `onSearchDone(isReallyFinished)`: lists the results of the engines
    /// that answered (under their names when there are several); A is
    /// refused until all have answered.
    fn on_search_done(&mut self, really_finished: bool) {
        self.result_list.borrow_mut().clear();
        self.run_pending_info_pane();

        let grouped = self.engines.len() > 1;
        let mut groups = Vec::new();
        let mut results = Vec::new();
        for engine in &self.engines {
            if engine.results.is_empty() {
                continue;
            }
            groups.push((results.len(), engine.name.clone()));
            results.extend(engine.results.iter().cloned());
        }
        self.scraper_results = results;

        let font = font_medium();
        let color = menu_theme().text_color;
        if self.scraper_results.is_empty() && !really_finished {
            // still searching: nothing to list yet
        } else if self.scraper_results.is_empty() {
            // Check if the scraper used is still valid
            if !is_valid_configured_scraper() {
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    &string_util::to_upper(
                        "Configured scraper is no longer available.\nPlease change the scraping source in the settings.",
                    ),
                    tr("FINISH"),
                    self.skip_callback.clone(),
                    "",
                    None,
                    "",
                    None,
                )));
            } else {
                let mut row = ComponentListRow::new();
                row.add_element(
                    gui_component::make(TextComponent::with_text(
                        tr("NO GAMES FOUND - SKIP"),
                        font,
                        color,
                        Alignment::Left,
                    )),
                    true,
                    true,
                );

                if let Some(skip) = self.skip_callback.clone() {
                    row.make_accept_input_handler(move || skip());
                }

                self.result_list.borrow_mut().add_row(&row, false);
                self.grid.borrow_mut().reset_cursor();
            }
        } else {
            let mut row = ComponentListRow::new();
            for i in 0..self.scraper_results.len() {
                if grouped && let Some((_, name)) = groups.iter().find(|(start, _)| *start == i) {
                    self.result_list
                        .borrow_mut()
                        .add_group(&string_util::to_upper(name), false);
                }
                row.elements.clear();
                row.add_element(
                    gui_component::make(TextComponent::with_text(
                        &string_util::to_upper(self.scraper_results[i].mdl.get("name")),
                        font.clone(),
                        color,
                        Alignment::Left,
                    )),
                    true,
                    true,
                );
                let pending = self.return_pending.clone();
                // returnResult(mScraperResults.at(i)), run by the component
                // once the list's input returns (see the module docs)
                row.make_accept_input_handler(move || pending.set(Some(i)));
                self.result_list
                    .borrow_mut()
                    .add_row_ex(&row, false, true, &i.to_string());
            }
            self.grid.borrow_mut().reset_cursor();
        }

        if !really_finished {
            return;
        }

        self.block_accept = false;
        self.update_info_pane();

        if self.search_type == SearchType::AlwaysAcceptFirstResult {
            if self.scraper_results.is_empty() {
                if let Some(skip) = self.skip_callback.clone() {
                    skip();
                }
            } else {
                let first = self.scraper_results[0].clone();
                self.return_result(first);
            }
        } else if self.search_type == SearchType::AlwaysAcceptMatchingCrc {
            // TODO
        }
    }

    /// `onSearchError`.
    fn on_search_error(&mut self, error: &str) {
        log::info!("ScraperSearchComponent search error: {error}");
        let weak = self.self_weak.clone();
        let last_search = self.last_search.clone();
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            &string_util::to_upper(error),
            tr("RETRY"),
            Some(Rc::new(move || {
                // std::bind(&ScraperSearchComponent::search, this, mLastSearch)
                if let (Some(this), Some(last_search)) = (weak.upgrade(), &last_search) {
                    this.borrow_mut().search(last_search);
                }
            })),
            tr("SKIP"),
            self.skip_callback.clone(),
            tr("CANCEL"),
            self.cancel_callback.clone(),
        )));
    }

    /// `getSelectedIndex`.
    fn get_selected_index(&self) -> i32 {
        let list_selected = self
            .grid
            .borrow()
            .get_selected_component()
            .is_some_and(|c| same(&c, &self.result_list));
        if self.scraper_results.is_empty() || !list_selected {
            return -1;
        }

        // Batocera: the row's user data (group headers have rows)
        self.result_list
            .borrow()
            .get_selected_user_data()
            .parse()
            .unwrap_or(-1)
    }

    /// `updateInfoPane`.
    fn update_info_pane(&mut self) {
        let mut i = self.get_selected_index();
        if self.search_type == SearchType::AlwaysAcceptFirstResult
            && !self.scraper_results.is_empty()
        {
            i = 0;
        }

        if i != -1 && self.scraper_results.len() as i32 > i {
            let res = &self.scraper_results[i as usize];
            self.result_name
                .borrow_mut()
                .set_text(&string_util::to_upper(res.mdl.get("name")));
            self.result_desc
                .borrow_mut()
                .set_text(&string_util::to_upper(res.mdl.get("desc")));
            self.desc_container.borrow_mut().reset();

            self.result_thumbnail.borrow_mut().set_image("", false);
            let thumb = if res.thumbnail_url.is_empty() {
                &res.image_url
            } else {
                &res.thumbnail_url
            };
            if !thumb.is_empty() {
                self.thumbnail_req = Some(HttpReq::new(thumb));
            } else {
                self.thumbnail_req = None;
            }

            // metadata
            self.md_rating
                .borrow_mut()
                .set_value(&string_util::to_upper(res.mdl.get("rating")));
            self.md_release_date
                .borrow_mut()
                .set_value(&string_util::to_upper(res.mdl.get("releasedate")));
            self.md_developer
                .borrow_mut()
                .set_text(&string_util::to_upper(res.mdl.get("developer")));
            self.md_publisher
                .borrow_mut()
                .set_text(&string_util::to_upper(res.mdl.get("publisher")));
            self.md_genre
                .borrow_mut()
                .set_text(&string_util::to_upper(res.mdl.get("genre")));
            self.md_players
                .borrow_mut()
                .set_text(&string_util::to_upper(res.mdl.get("players")));
            self.grid.borrow_mut().on_size_changed();
        } else {
            self.result_name.borrow_mut().set_text("");
            self.result_desc.borrow_mut().set_text("");
            self.result_thumbnail.borrow_mut().set_image("", false);

            // metadata
            self.md_rating.borrow_mut().set_value("");
            self.md_release_date.borrow_mut().set_value("");
            self.md_developer.borrow_mut().set_text("");
            self.md_publisher.borrow_mut().set_text("");
            self.md_genre.borrow_mut().set_text("");
            self.md_players.borrow_mut().set_text("");
        }
    }

    /// `returnResult`: resolve any metadata assets that need to be
    /// downloaded and return.
    fn return_result(&mut self, result: ScraperSearchResult) {
        self.block_accept = true;

        // resolve metadata image before returning
        if result.has_media() {
            let last_search = self
                .last_search
                .as_ref()
                .expect("returnResult without a search");
            let handle = resolve_meta_data_assets(&result, last_search);
            self.set_busy_text(&format!(
                "{} {}",
                tr("DOWNLOADING"),
                string_util::to_upper(handle.get_current_item())
            ));
            self.md_resolve_handle = Some(handle);
            return;
        }

        // ES calls mAcceptCallback unchecked (std::bad_function_call when
        // unset); nothing happens here
        if let Some(accept) = self.accept_callback.clone() {
            accept(&result);
        }
    }

    /// `updateThumbnail`.
    fn update_thumbnail(&mut self) {
        let mut req = self.thumbnail_req.take().expect("checked by update");
        if req.status() == HttpStatus::Success {
            self.result_thumbnail
                .borrow_mut()
                .set_image_data(req.get_content(), false);
            self.grid.borrow_mut().on_size_changed(); // a hack to fix the thumbnail position since its size changed
        } else {
            log::warn!("thumbnail req failed: {}", req.get_error_msg());
            self.result_thumbnail.borrow_mut().set_image("", false);
        }

        // mThumbnailReq.reset()
        drop(req);
    }

    /// `openInputScreen(params)`: ES keeps a reference to `params` and
    /// writes the entered name to its `nameOverride` before searching, so
    /// the host's params remember it; here the host's params are shared.
    pub fn open_input_screen(&mut self, params: &Rc<RefCell<ScraperSearchParams>>) {
        let weak = self.self_weak.clone();
        let target = params.clone();
        let search_for_func = Rc::new(move |name: &str| {
            target.borrow_mut().name_override = name.to_owned();
            if let Some(this) = weak.upgrade() {
                let params = target.borrow().clone();
                this.borrow_mut().search(&params);
            }
        });

        self.stop();
        let initial = {
            let p = params.borrow();
            // initial value is last search if there was one, otherwise the clean path name
            if p.name_override.is_empty() {
                p.game.get_clean_name()
            } else {
                p.name_override.clone()
            }
        };
        window::push_gui(gui_component::make(GuiTextEditPopup::new_ex(
            tr("SEARCH FOR"),
            &initial,
            search_for_func,
            false,
            tr("SEARCH"),
        )));
    }

    /// `mBlockAccept`.
    pub fn is_accept_blocked(&self) -> bool {
        self.block_accept
    }

    /// `mResultList`.
    pub fn result_list(&self) -> &Rc<RefCell<ComponentList>> {
        &self.result_list
    }

    /// `mScraperResults`.
    pub fn results(&self) -> &[ScraperSearchResult] {
        &self.scraper_results
    }

    /// `mResultName`, `mResultDesc`, `mMD_Developer`, `mMD_Publisher`,
    /// `mMD_Genre`, `mMD_Players` texts, in that order.
    pub fn info_texts(&self) -> [String; 6] {
        [
            &self.result_name,
            &self.result_desc,
            &self.md_developer,
            &self.md_publisher,
            &self.md_genre,
            &self.md_players,
        ]
        .map(|t| t.borrow().text().to_owned())
    }

    /// `mMD_Rating` and `mMD_ReleaseDate` values.
    pub fn info_values(&self) -> [String; 2] {
        [
            self.md_rating.borrow().get_value(),
            self.md_release_date.borrow().get_value(),
        ]
    }

    /// `mResultThumbnail`.
    pub fn thumbnail(&self) -> &Rc<RefCell<ImageComponent>> {
        &self.result_thumbnail
    }

    /// Whether a search, a thumbnail or an asset download is in progress.
    pub fn is_busy(&self) -> bool {
        self.is_searching() || self.thumbnail_req.is_some() || self.md_resolve_handle.is_some()
    }

    /// `mGrid`.
    pub fn grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.grid
    }
}

impl GuiComponent for ScraperSearchComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        self.grid.borrow_mut().set_size_v(size);

        if size.x == 0.0 || size.y == 0.0 {
            return;
        }

        {
            let mut grid = self.grid.borrow_mut();

            // column widths
            if self.search_type == SearchType::AlwaysAcceptFirstResult {
                grid.set_col_width_perc(0, 0.02, true); // looks better when this is higher in auto mode
            } else {
                grid.set_col_width_perc(0, 0.01, true);
            }

            grid.set_col_width_perc(1, 0.25, true);
            grid.set_col_width_perc(2, 0.25, true);

            // row heights
            if self.search_type == SearchType::AlwaysAcceptFirstResult {
                // show name
                let h = font_height(&self.result_name) * 1.6 / grid.get_size().y;
                grid.set_row_height_perc(0, h, true); // result name
            } else {
                grid.set_row_height_perc(0, 0.0825, true); // hide name but do padding
            }

            if self.search_type == SearchType::AlwaysAcceptFirstResult {
                grid.set_row_height_perc(2, 0.2, true);
            } else {
                grid.set_row_height_perc(1, 0.505, true);
            }
        }

        let boxart_cell_scale = 0.9;

        // limit thumbnail size using setMaxHeight - we do this instead of letting mGrid call setSize because it maintains the aspect ratio
        // we also pad a little so it doesn't rub up against the metadata labels
        let (col1, col2, col3, row1) = {
            let grid = self.grid.borrow();
            (
                grid.get_col_width(1),
                grid.get_col_width(2),
                grid.get_col_width(3),
                grid.get_row_height(1),
            )
        };
        self.result_thumbnail
            .borrow_mut()
            .set_max_size(col1 * boxart_cell_scale, row1);

        // metadata
        self.resize_metadata();

        let desc_font_height = font_height(&self.result_desc);
        if self.search_type != SearchType::AlwaysAcceptFirstResult {
            self.desc_container
                .borrow_mut()
                .set_size(col1 * boxart_cell_scale + col2, desc_font_height * 3.0);
        } else {
            self.desc_container
                .borrow_mut()
                .set_size(col3 * boxart_cell_scale, desc_font_height * 8.0);
        }

        let w = self.desc_container.borrow().get_size().x;
        self.result_desc.borrow_mut().set_size(w, 0.0); // make desc text wrap at edge of container

        self.grid.borrow_mut().on_size_changed();

        self.busy_anim.set_size_v(size);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // Batocera: BACK while searching keeps the results found so far
        if config.is_mapped_to(crate::core::input_config::button_back(), input)
            && input.value != 0
            && self.block_accept
            && self.md_resolve_handle.is_none()
            && self.engines.len() > 1
            && self.is_searching()
        {
            self.stop();
            self.on_search_done(true);
            return true;
        }

        if config.is_mapped_to(crate::core::input_config::button_ok(), input)
            && input.value != 0
            && self.block_accept
        {
            return true;
        }

        // GuiComponent::input
        let mut consumed = false;
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                consumed = true;
                break;
            }
        }

        // what the list's callbacks did inline in ES
        self.run_pending_info_pane();
        self.run_pending_return();

        consumed
    }

    fn update(&mut self, delta_time: i32) {
        // GuiComponent::update
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
        self.run_pending_info_pane();

        if self.block_accept {
            self.busy_anim.update(delta_time);
        }

        if self
            .thumbnail_req
            .as_mut()
            .is_some_and(|r| r.status() != HttpStatus::InProgress)
        {
            self.update_thumbnail();
        }

        let mut check_done = false;
        let alone = self.engines.len() == 1;
        let mut i = 0;
        while i < self.engines.len() {
            let engine = &mut self.engines[i];
            i += 1;
            let Some(handle) = engine.handle.as_mut() else {
                continue;
            };
            // (status() updates the handle again; ES bug fixed: in ES this
            // turned a failed search into ASYNC_DONE, see
            // ScraperSearchHandle::update)
            let status = handle.status();
            if status == AsyncHandleStatus::InProgress {
                continue;
            }
            let results = handle.get_results().clone();
            let status_string = handle.get_status_string();
            let md5 = handle.take_rom_md5();

            // we reset here because onSearchDone in auto mode can call mSkipCallback() which can call
            // another search() which will set our mSearchHandle to something important
            engine.handle = None;

            // Batocera: the MD5 the search computed is kept
            if let (Some(md5), Some(search)) = (md5, &self.last_search) {
                search
                    .game
                    .get_source_file_data()
                    .metadata
                    .borrow_mut()
                    .set("md5", md5);
            }

            if status == AsyncHandleStatus::Done {
                engine.results = results;
                check_done = true;
            } else if alone {
                self.on_search_error(&status_string);
                return;
            } else {
                // among several, a failed engine is left out
                log::info!(
                    "ScraperSearchComponent {} error: {status_string}",
                    engine.name
                );
                engine.error = status_string;
                check_done = true;
            }
        }

        if check_done {
            let finished = !self.is_searching();
            self.on_search_done(finished);
            if finished {
                // onSearchDone in auto mode may have started another search
                // or deleted us: nothing else this update
                return;
            }
        }

        if self
            .md_resolve_handle
            .as_mut()
            .is_some_and(|h| h.status() != AsyncHandleStatus::InProgress)
        {
            let handle = self.md_resolve_handle.as_mut().expect("checked above");
            if handle.status() == AsyncHandleStatus::Done {
                let result = handle.get_result().clone();
                self.md_resolve_handle = None;
                self.set_busy_text(tr("WORKING..."));

                // this might end in us being deleted, depending on mAcceptCallback - so make sure this is the last thing we do in update()
                self.return_result(result);
            } else if handle.status() == AsyncHandleStatus::Error {
                let error = handle.get_status_string();
                self.on_search_error(&error);
                self.md_resolve_handle = None;
                self.set_busy_text(tr("WORKING..."));
            }
        } else if let Some(handle) = &self.md_resolve_handle {
            let item = format!(
                "{} {}",
                tr("DOWNLOADING"),
                string_util::to_upper(handle.get_current_item())
            );
            self.set_busy_text(&item);
        }
    }

    /// ES quirk: ignores `isVisible()`.
    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        self.base.render_children(&trans);

        if self.block_accept {
            let size = self.base.size();
            renderer::set_matrix(&trans);
            renderer::draw_rect(0.0, 0.0, size.x, size.y, 0x00000011, 0x00000011);

            self.busy_anim.render(&trans);
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.grid.borrow_mut().get_help_prompts();
        if self.get_selected_index() != -1 {
            prompts.push((
                crate::core::input_config::button_ok().to_owned(),
                "accept result".to_owned(),
            ));
        }

        prompts
    }

    fn on_focus_gained(&mut self) {
        self.grid.borrow_mut().on_focus_gained();
    }

    fn on_focus_lost(&mut self) {
        self.grid.borrow_mut().on_focus_lost();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture, RIGHT, START, UP};
    use crate::app::platform_id::PlatformId;
    use crate::app::scrapers::games_db_json_scraper_resources::test_api_url as gamesdb_api_url;
    use crate::app::scrapers::games_db_json_scraper_resources::tests::resource_routes;
    use crate::app::scrapers::scraper::test_util::{TestRoute, TestServer};
    use crate::app::scrapers::screen_scraper::test_api_url;
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::settings;

    type Log = Rc<RefCell<Vec<String>>>;

    /// A ScreenScraper answer for one game whose box art is
    /// `<image_base>/img.png?id=1`.
    pub fn screenscraper_game(image_base: &str, name: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Data><jeu id="1">
  <noms><nom region="us">{name}</nom></noms>
  <editeur>SEGA</editeur><developpeur>Sonic Team</developpeur>
  <joueurs>2</joueurs><note>18</note>
  <synopsis><synopsis langue="en">Fast hedgehog.</synopsis></synopsis>
  <dates><date region="us">1991-06-23</date></dates>
  <genres><genre langue="en" principale="1">Platform</genre></genres>
  <medias><media type="box-2D" region="us" format="png">{image_base}/img.png?id=1</media></medias>
</jeu></Data>"#
        )
        .into_bytes()
    }

    /// A 4x2 PNG.
    pub fn png() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            2,
            image::Rgba([255, 0, 0, 255]),
        ))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
        out.into_inner()
    }

    pub fn result(name: &str, developer: &str) -> ScraperSearchResult {
        let mut r = ScraperSearchResult::new();
        r.mdl.set("name", name);
        r.mdl.set("desc", format!("about {name}"));
        r.mdl.set("developer", developer);
        r.mdl.set("publisher", "pub");
        r.mdl.set("genre", "Shooter");
        r.mdl.set("players", "2");
        r.mdl.set("rating", "0.8");
        r.mdl.set("releasedate", "19910623T000000");
        r
    }

    fn send(comp: &Rc<RefCell<ScraperSearchComponent>>, id: i32) -> bool {
        let cfg = test_util::keyboard();
        let key = |v| Input::new(DEVICE_KEYBOARD, InputType::Key, id, v, false);
        let consumed = comp.borrow_mut().input(&cfg, key(1));
        comp.borrow_mut().input(&cfg, key(0));
        window::flush_deferred();
        consumed
    }

    /// `onSearchDone` with `results` from the configured engine.
    fn done_with(comp: &Rc<RefCell<ScraperSearchComponent>>, results: Vec<ScraperSearchResult>) {
        let mut c = comp.borrow_mut();
        c.engines = vec![EngineSearch {
            name: "ScreenScraper".to_owned(),
            handle: None,
            results,
            error: String::new(),
        }];
        c.on_search_done(true);
    }

    fn component(search_type: SearchType, log: &Log) -> Rc<RefCell<ScraperSearchComponent>> {
        // ScreenScraper only, ES's single picture
        settings::set_string("DisabledManualScrapers", "TheGamesDB;HfsDB;IGDB;ArcadeDB");
        settings::set_string("ScrapperImageSrc", "box-2D");
        settings::set_string("ScrapperThumbSrc", "");
        settings::set_string("ScrapperLogoSrc", "");
        let comp = ScraperSearchComponent::new(search_type);
        let (accept, skip, cancel) = (log.clone(), log.clone(), log.clone());
        {
            let mut c = comp.borrow_mut();
            c.set_accept_callback(Some(Rc::new(move |r: &ScraperSearchResult| {
                accept.borrow_mut().push(format!(
                    "accept {} image={}",
                    r.mdl.get("name"),
                    r.mdl.get("image")
                ));
            })));
            c.set_skip_callback(Some(Rc::new(move || {
                skip.borrow_mut().push("skip".to_owned())
            })));
            c.set_cancel_callback(Some(Rc::new(move || {
                cancel.borrow_mut().push("cancel".to_owned())
            })));
            c.set_size(1216.0, 420.0);
        }
        comp
    }

    /// Updates until `done` holds.
    fn pump(comp: &Rc<RefCell<ScraperSearchComponent>>, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            comp.borrow_mut().update(16);
            window::flush_deferred();
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn accept_prompt() -> HelpPrompt {
        (
            crate::core::input_config::button_ok().to_owned(),
            "accept result".to_owned(),
        )
    }

    #[test]
    fn browsing_results_updates_the_info_pane_and_a_accepts_the_selected_one() {
        let _fx = Fixture::new();
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);
        assert_eq!(comp.borrow().get_search_type(), SearchType::NeverAutoAccept);

        done_with(
            &comp,
            vec![result("Gradius", "Konami"), result("R-Type", "Irem")],
        );
        {
            let c = comp.borrow();
            assert!(!c.is_accept_blocked());
            assert_eq!(c.result_list().borrow().size(), 2);
            // no thumbnail URL: no request
            assert!(!c.is_busy());
            assert_eq!(
                c.info_texts(),
                ["GRADIUS", "ABOUT GRADIUS", "KONAMI", "PUB", "SHOOTER", "2"].map(String::from)
            );
            assert_eq!(
                c.info_values(),
                ["0.8", "19910623T000000"].map(String::from)
            );
        }
        assert_eq!(
            comp.borrow_mut().get_help_prompts().last(),
            Some(&accept_prompt())
        );

        // the cursor moves: the pane follows when the cursor stops
        assert!(send(&comp, DOWN));
        assert_eq!(comp.borrow().info_texts()[0], "R-TYPE");
        assert!(send(&comp, UP));
        assert_eq!(comp.borrow().info_texts()[0], "GRADIUS");
        send(&comp, DOWN);

        // A on a row: no image to download, accepted at once
        assert!(send(&comp, A));
        assert_eq!(*log.borrow(), ["accept R-Type image="]);
        assert!(comp.borrow().is_accept_blocked());

        // blocked: A is swallowed
        log.borrow_mut().clear();
        assert!(send(&comp, A));
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn no_results_offer_to_skip_or_report_a_missing_scraper() {
        let _fx = Fixture::new();
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);

        done_with(&comp, Vec::new());
        assert_eq!(comp.borrow().result_list().borrow().size(), 1);
        assert_eq!(comp.borrow().info_texts()[0], "");
        // no result: no "accept result" prompt
        assert!(
            !comp
                .borrow_mut()
                .get_help_prompts()
                .contains(&accept_prompt())
        );
        assert!(send(&comp, A));
        assert_eq!(*log.borrow(), ["skip"]);
        log.borrow_mut().clear();

        // the configured scraper disappeared
        settings::set_string("Scraper", "Nope");
        done_with(&comp, Vec::new());
        assert_eq!(comp.borrow().result_list().borrow().size(), 0);
        {
            let top = window::peek_gui().unwrap();
            let top = top.borrow();
            let msg = top.as_any().downcast_ref::<GuiMsgBox>().unwrap();
            assert_eq!(
                msg.msg().borrow().text(),
                "CONFIGURED SCRAPER IS NO LONGER AVAILABLE.\nPLEASE CHANGE THE SCRAPING SOURCE IN THE SETTINGS."
            );
            assert_eq!(msg.buttons()[0].borrow().get_text(), "FINISH");
        }
        test_util::press(&test_util::keyboard(), A);
        assert_eq!(*log.borrow(), ["skip"]);
    }

    #[test]
    fn automatic_mode_accepts_the_first_result_or_skips() {
        let _fx = Fixture::new();
        let log = Log::default();
        let comp = component(SearchType::AlwaysAcceptFirstResult, &log);

        done_with(
            &comp,
            vec![result("Gradius", "Konami"), result("R-Type", "Irem")],
        );
        assert_eq!(*log.borrow(), ["accept Gradius image="]);
        // the pane shows the first result although the list is not shown
        assert_eq!(comp.borrow().info_texts()[0], "GRADIUS");

        log.borrow_mut().clear();
        done_with(&comp, Vec::new());
        assert_eq!(*log.borrow(), ["skip"]);
    }

    #[test]
    fn a_search_downloads_the_thumbnail_and_the_accepted_image() {
        let fx = Fixture::new();
        let images = TestServer::start(vec![("/img.png".to_owned(), png())]);
        let api = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            screenscraper_game(&images.base, "Sonic The Hedgehog"),
        )]);
        test_api_url::set(Some(format!("{}/api2", api.base)));
        let system = fx.system("megadrive", &[PlatformId::SegaMegaDrive], &["Sonic.zip"]);
        let game = test_util::child(system.get_root_folder(), "Sonic");
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);

        let params = ScraperSearchParams {
            system: system.clone(),
            game: game.clone(),
            name_override: String::new(),
        };
        comp.borrow_mut().search(&params);
        assert!(comp.borrow().is_accept_blocked());
        assert!(send(&comp, A));
        assert!(log.borrow().is_empty());

        pump(&comp, || comp.borrow().result_list().borrow().size() == 1);
        assert!(!comp.borrow().is_accept_blocked());
        assert_eq!(
            comp.borrow().info_texts(),
            [
                "SONIC THE HEDGEHOG",
                "FAST HEDGEHOG.",
                "SONIC TEAM",
                "SEGA",
                "PLATFORM",
                "2"
            ]
            .map(String::from)
        );
        let release = comp.borrow().results()[0].mdl.get("releasedate").to_owned();
        assert_eq!(comp.borrow().info_values(), ["0.9".to_owned(), release]);

        // the thumbnail (image URL + "&maxheight=250") arrives
        pump(&comp, || comp.borrow().thumbnail().borrow().has_image());
        assert_eq!(
            comp.borrow().thumbnail().borrow().get_texture_size(),
            Vec2i::new(4, 2)
        );

        // accept: the image is downloaded first
        assert!(send(&comp, A));
        assert!(log.borrow().is_empty());
        pump(&comp, || !log.borrow().is_empty());
        // Batocera: next to the ROMs
        let image = format!("{}/megadrive/images/Sonic-image.png", fx.roms);
        assert_eq!(
            *log.borrow(),
            [format!("accept Sonic The Hedgehog image={image}")]
        );
        assert_eq!(std::fs::read(&image).unwrap(), png());
        assert_eq!(
            images.requests(),
            ["/img.png?id=1&maxheight=250", "/img.png?id=1"]
        );
        test_api_url::set(None);
    }

    #[test]
    fn a_failed_search_or_download_asks_what_to_do() {
        let fx = Fixture::new();
        // an HTTP error: the search fails
        let server = TestServer::start_with(vec![TestRoute::ok("/api2/", "Erreur").status(500)]);
        test_api_url::set(Some(format!("{}/api2", server.base)));
        let system = fx.system("megadrive", &[PlatformId::SegaMegaDrive], &["Sonic.zip"]);
        let game = test_util::child(system.get_root_folder(), "Sonic");
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);
        let params = ScraperSearchParams {
            system: system.clone(),
            game,
            name_override: String::new(),
        };
        let failing = || {
            let mut r = result("Gradius", "Konami");
            // nothing listens there: the download fails (an HTTP error
            // status would be a success, like with curl)
            r.image_url = "http://127.0.0.1:1/missing.png".to_owned();
            vec![r]
        };
        let msg_box = || {
            let top = window::peek_gui().unwrap();
            let top = top.borrow();
            let msg = top.as_any().downcast_ref::<GuiMsgBox>().unwrap();
            let buttons: Vec<String> = msg
                .buttons()
                .iter()
                .map(|b| b.borrow().get_text().to_owned())
                .collect();
            (msg.msg().borrow().text().to_owned(), buttons)
        };
        let cfg = test_util::keyboard();

        // ES bug fixed: the error is shown (ES turned the failed search
        // handle "done" when polled again: "NO GAMES FOUND")
        comp.borrow_mut().search(&params);
        pump(&comp, || window::get_gui_stack_size() == 1);
        assert_eq!(
            msg_box(),
            (
                "ERREUR".to_owned(),
                vec!["RETRY".to_owned(), "SKIP".to_owned(), "CANCEL".to_owned()]
            )
        );
        assert!(comp.borrow().results().is_empty());
        // RETRY searches again with the last search
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 0);
        assert!(comp.borrow().is_accept_blocked());
        pump(&comp, || window::get_gui_stack_size() == 1);
        // CANCEL
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(*log.borrow(), ["cancel"]);
        assert_eq!(window::get_gui_stack_size(), 0);

        // a result whose image cannot be downloaded
        done_with(&comp, failing());
        assert!(send(&comp, A));
        pump(&comp, || window::get_gui_stack_size() == 1);
        assert_eq!(
            msg_box(),
            (
                "NETWORK ERROR: COULDN'T CONNECT TO SERVER".to_owned(),
                vec!["RETRY".to_owned(), "SKIP".to_owned(), "CANCEL".to_owned()]
            )
        );
        // SKIP
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(*log.borrow(), ["cancel", "skip"]);
        test_api_url::set(None);
    }

    #[test]
    fn the_input_screen_searches_for_the_entered_name() {
        let fx = Fixture::new();
        let server = TestServer::start(vec![]);
        test_api_url::set(Some(format!("{}/api2", server.base)));
        let system = fx.system(
            "megadrive",
            &[PlatformId::SegaMegaDrive],
            &["Sonic (USA).zip"],
        );
        let game = test_util::child(system.get_root_folder(), "Sonic (USA)");
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);
        let params = Rc::new(RefCell::new(ScraperSearchParams {
            system,
            game,
            name_override: String::new(),
        }));

        done_with(&comp, vec![result("Gradius", "Konami")]);
        comp.borrow_mut().block_accept = true;
        comp.borrow_mut().open_input_screen(&params);
        // stop(): accepting is possible again, nothing in progress
        assert!(!comp.borrow().is_accept_blocked());
        let popup_value = || {
            let top = window::peek_gui().unwrap();
            let top = top.borrow();
            let popup = top.as_any().downcast_ref::<GuiTextEditPopup>().unwrap();
            popup.text().borrow().get_value()
        };
        // the clean name
        assert_eq!(popup_value(), "Sonic");
        let cfg = test_util::keyboard();
        // the on-screen keyboard: A edits the text field, RETURN stops
        test_util::press(&cfg, A);
        window::text_input(" 2");
        test_util::press(&cfg, A);
        test_util::press(&cfg, START); // SEARCH
        assert_eq!(window::get_gui_stack_size(), 0);
        assert_eq!(params.borrow().name_override, "Sonic 2");
        assert!(comp.borrow().is_accept_blocked());
        pump(&comp, || !comp.borrow().is_busy());
        assert!(
            server
                .requests()
                .iter()
                .any(|r| r.ends_with("&recherche=Sonic%202&systemeid=1"))
        );

        // the next input screen starts from the override
        comp.borrow_mut().open_input_screen(&params);
        assert_eq!(popup_value(), "Sonic 2");
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 0);
        test_api_url::set(None);
    }

    #[test]
    fn every_included_engine_is_searched() {
        let fx = Fixture::new();
        let images = TestServer::start(vec![("/img.png".to_owned(), png())]);
        let ss = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            screenscraper_game(&images.base, "Sonic The Hedgehog"),
        )]);
        test_api_url::set(Some(format!("{}/api2", ss.base)));
        let mut routes = resource_routes();
        routes.push((
            "/v1/Games/ByGameName".to_owned(),
            br#"{"data":{"games":[{"id":5,"game_title":"Sonic 1","overview":"x"}]},
              "include":{"boxart":{"base_url":{"thumb":"t","large":"l"},"data":{}}}}"#
                .to_vec(),
        ));
        let tgdb = TestServer::start(routes);
        gamesdb_api_url::set(Some(format!("{}/v1", tgdb.base)));
        let system = fx.system("megadrive", &[PlatformId::SegaMegaDrive], &["Sonic.zip"]);
        let game = test_util::child(system.get_root_folder(), "Sonic");
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);
        settings::set_string("DisabledManualScrapers", "HfsDB;IGDB;ArcadeDB");
        let params = ScraperSearchParams {
            system,
            game,
            name_override: String::new(),
        };

        comp.borrow_mut().search(&params);
        assert_eq!(comp.borrow().engines.len(), 2);
        pump(&comp, || !comp.borrow().is_busy());
        let c = comp.borrow();
        assert!(!c.is_accept_blocked());
        // both engines' results, in the engines' order
        let names: Vec<&str> = c.results().iter().map(|r| r.mdl.get("name")).collect();
        assert_eq!(names, ["Sonic The Hedgehog", "Sonic 1"]);
        assert_eq!(c.results()[1].scraper, "TheGamesDB");
        drop(c);

        // an excluded engine is not searched
        settings::set_string(
            "DisabledManualScrapers",
            "ScreenScraper;HfsDB;IGDB;ArcadeDB",
        );
        comp.borrow_mut().search(&params);
        assert_eq!(comp.borrow().engines.len(), 1);
        assert_eq!(comp.borrow().engines[0].name, "TheGamesDB");
        comp.borrow_mut().stop();

        // BACK while searching keeps what was found
        settings::set_string("DisabledManualScrapers", "HfsDB;IGDB;ArcadeDB");
        comp.borrow_mut().search(&params);
        {
            let mut c = comp.borrow_mut();
            c.engines[0].handle = None;
            c.engines[0].results = vec![result("Gradius", "Konami")];
        }
        assert!(send(&comp, B));
        let c = comp.borrow();
        assert!(!c.is_busy());
        assert!(!c.is_accept_blocked());
        assert_eq!(c.results().len(), 1);
        drop(c);

        test_api_url::set(None);
        gamesdb_api_url::set(None);
    }

    #[test]
    fn the_busy_text_names_the_media_downloaded() {
        let _fx = Fixture::new();
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);
        let text = || {
            let c = comp.borrow();
            let label = busy_text(&c.busy_anim).unwrap();
            let label = label.borrow();
            label
                .as_any()
                .downcast_ref::<TextComponent>()
                .unwrap()
                .text()
                .to_owned()
        };
        assert_eq!(text(), "WORKING...");
        comp.borrow_mut().set_busy_text(tr("DOWNLOADING VIDEO"));
        assert_eq!(text(), "DOWNLOADING VIDEO");
    }

    #[test]
    fn layout_and_busy_overlay() {
        let _fx = Fixture::new();
        let rec = crate::core::components::test_util::Recorder::install(1280, 720);
        let log = Log::default();
        let comp = component(SearchType::NeverAutoAccept, &log);
        {
            let c = comp.borrow();
            let grid = c.grid().borrow();
            assert!((grid.get_col_width(0) - 1216.0 * 0.01).abs() < 1e-3);
            assert!((grid.get_col_width(1) - 1216.0 * 0.25).abs() < 1e-3);
            assert!((grid.get_row_height(0) - 420.0 * 0.0825).abs() < 1e-3);
            assert!((grid.get_row_height(1) - 420.0 * 0.505).abs() < 1e-3);
        }
        let auto = component(SearchType::AlwaysAcceptFirstResult, &log);
        {
            let c = auto.borrow();
            let grid = c.grid().borrow();
            assert!((grid.get_col_width(0) - 1216.0 * 0.02).abs() < 1e-3);
            assert!((grid.get_row_height(2) - 420.0 * 0.2).abs() < 1e-3);
        }

        // blocked: a translucent rectangle over the component, then the
        // busy animation
        comp.borrow_mut().block_accept = true;
        comp.borrow_mut().render(&Transform::IDENTITY);
        let blocked = rec.frame();
        comp.borrow_mut().block_accept = false;
        comp.borrow_mut().render(&Transform::IDENTITY);
        let free = rec.frame();
        assert!(blocked.len() > free.len());
    }

    /// A `batocera` menu theme: the result's name and description in the
    /// text color, the metadata labels and values in the menu theme's
    /// small text (Batocera's `resizeMetadata`). RetroPie themes: ES's
    /// fonts and colors.
    #[test]
    fn batocera_menu_theme_styles_the_texts() {
        use crate::core::components::menu_theme::menu_theme;
        use crate::core::components::test_util::use_blur_menu_theme;
        let _fx = Fixture::new();
        use_blur_menu_theme(true);
        let c = ScraperSearchComponent::new(SearchType::NeverAutoAccept);
        c.borrow_mut().set_size(1000.0, 500.0);
        {
            let c = c.borrow();
            assert_eq!(c.result_name.borrow().get_color(), 0x969696FF);
            let label = c.md_pairs[0].first.borrow();
            assert_eq!(label.get_color(), 0x646464FF);
            assert!(Rc::ptr_eq(
                &label.get_font().unwrap(),
                &menu_theme().text_small_font()
            ));
        }
        use_blur_menu_theme(false);
        let c = ScraperSearchComponent::new(SearchType::NeverAutoAccept);
        c.borrow_mut().set_size(1000.0, 500.0);
        let c = c.borrow();
        assert_eq!(c.result_name.borrow().get_color(), 0x777777FF);
        let label = c.md_pairs[0].first.borrow();
        assert_eq!(label.get_color(), 0x666666FF);
        assert_eq!(
            label.get_font().unwrap().get_path(),
            crate::core::resources::font::FONT_PATH_REGULAR
        );
    }
}
