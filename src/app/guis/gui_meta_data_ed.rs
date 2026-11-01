//! Port of `es-app/src/guis/GuiMetaDataEd.{h,cpp}`: the metadata editor of
//! a game or folder (one editor per non-statistic metadata field), with
//! the scrape, save, cancel and delete buttons.
//!
//! ES's `MetaDataList* md` is `&file->metadata`; here the [`FileDataRef`]
//! whose `metadata` it is. What the button and message box callbacks use
//! (`this` in ES: the editors, the metadata, the callbacks) is shared with
//! them through `Inner`; `delete this` is [`window::remove_gui`].

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::components::rating_component::RatingComponent;
use crate::app::file_data::FileDataRef;
use crate::app::guis::gui_game_scraper::GuiGameScraper;
use crate::app::meta_data::{GameMetadata, MetaDataDecl, MetaDataType};
use crate::app::platform_id::PlatformId;
use crate::app::scrapers::scraper::{ScraperSearchParams, ScraperSearchResult};
use crate::core::components::button_component::ButtonComponent;
use crate::core::components::component_grid::ComponentGrid;
use crate::core::components::component_list::{ComponentList, ComponentListRow};
use crate::core::components::date_time_component::DateTimeComponent;
use crate::core::components::date_time_edit_component::{DateTimeEditComponent, DisplayMode};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::{make_button_grid, title_vert_padding};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, ComponentRef, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, FONT_PATH_LIGHT, Font, font_size_large, font_size_small,
};
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// What this GUI calls on `CollectionSystemManager` (ported separately);
/// the unit tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::collection_system_manager;
    use crate::app::file_data::FileDataRef;

    /// `CollectionSystemManager::get()->refreshCollectionSystems(file)`.
    pub fn refresh_collection_systems(file: &FileDataRef) {
        collection_system_manager::refresh_collection_systems(file);
    }
}
#[cfg(test)]
use crate::app::guis::test_util::ext;

/// `std::function<void()>` (the saved callback and the delete function).
pub type Callback = Rc<dyn Fn()>;

/// `while(window->peekGui() != ViewController::get()) delete
/// window->peekGui();`: the `ViewController` is the bottom of the window
/// stack (`main` pushes it first), so everything above the bottom GUI is
/// closed.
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

/// `std::ostream << float` (default precision 6, `%g`).
fn ostream_float(value: f32) -> String {
    let mut buf = [0u8; 64];
    // SAFETY: the buffer is writable for its length and the format string
    // takes exactly one double.
    let len = unsafe {
        libc::snprintf(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%g".as_ptr(),
            f64::from(value),
        )
    };
    let len = usize::try_from(len).unwrap_or(0).min(buf.len() - 1);
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

/// The members ES's lambdas reach through `this`.
struct Inner {
    id: ComponentId,

    scraper_params: ScraperSearchParams,

    editors: Vec<ComponentRef>,

    meta_data_decl: &'static [MetaDataDecl],
    /// The file whose `metadata` is ES's `mMetaData`.
    meta_data: FileDataRef,
    saved_callback: Option<Callback>,
    delete_func: Option<Callback>,
}

impl Inner {
    /// `save`.
    fn save(&self) {
        // remove game from index
        self.scraper_params
            .system
            .get_index()
            .borrow_mut()
            .remove_from_index(&self.scraper_params.game);

        debug_assert!(self.meta_data_decl.len() >= self.editors.len());
        // there may be less editfields than metadata entries as
        // statistic md fields are not shown to the user.
        // md statistic fields are not necessarily at the end of the md list
        let mut ed_idx = 0;
        for mdd in self.meta_data_decl {
            if !mdd.is_statistic {
                let value = self.editors[ed_idx].borrow().get_value();
                self.meta_data.metadata.borrow_mut().set(mdd.key, value);
                ed_idx += 1;
            }
        }

        // enter game in index
        self.scraper_params
            .system
            .get_index()
            .borrow_mut()
            .add_to_index(&self.scraper_params.game);

        if let Some(saved) = &self.saved_callback {
            saved();
        }

        // update respective Collection Entries
        ext::refresh_collection_systems(&self.scraper_params.game);

        self.scraper_params.system.on_meta_data_save_point();
        crate::app::gamelist::save_to_gamelist_recovery(&self.scraper_params.game);
    }

    /// `fetch`.
    fn fetch(self: &Rc<Self>) {
        let this = self.clone();
        let scr = GuiGameScraper::new(
            self.scraper_params.clone(),
            Rc::new(move |result: &ScraperSearchResult| this.fetch_done(result)),
        );
        window::push_gui(gui_component::make(scr));
    }

    /// `fetchDone`.
    fn fetch_done(&self, result: &ScraperSearchResult) {
        debug_assert!(self.meta_data_decl.len() >= self.editors.len());
        let mut ed_idx = 0;
        for mdd in self.meta_data_decl {
            if mdd.is_statistic {
                continue;
            }

            self.editors[ed_idx]
                .borrow_mut()
                .set_value(result.mdl.get(mdd.key));
            ed_idx += 1;
        }
    }

    /// `close(closeAllWindows)`.
    fn close(self: &Rc<Self>, close_all_windows: bool) {
        let dirty = self.has_changes();

        let close_func: Rc<dyn Fn()> = if !close_all_windows {
            let id = self.id;
            Rc::new(move || window::remove_gui(id))
        } else {
            Rc::new(close_all_above_view_controller)
        };

        if dirty {
            // changes were made, ask if the user wants to save them
            let this = self.clone();
            let save_and_close = close_func.clone();
            window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                "SAVE CHANGES?",
                "YES",
                Some(Rc::new(move || {
                    this.save();
                    save_and_close();
                })),
                "NO",
                Some(close_func),
                "",
                None,
            )));
        } else {
            close_func();
        }
    }

    /// `hasChanges`.
    fn has_changes(&self) -> bool {
        debug_assert!(self.meta_data_decl.len() >= self.editors.len());
        // find out if the user made any changes
        let mut ed_idx = 0;
        for mdd in self.meta_data_decl {
            if !mdd.is_statistic {
                let gamelist_val = self.meta_data.metadata.borrow().get(mdd.key).to_owned();
                let editor_val = self.editors[ed_idx].borrow().get_value();
                ed_idx += 1;
                if mdd.key == "rating" {
                    // needed to catch "0", "0.0" or ".<d>" (and "1.0") from gamelist string rating
                    // getValue() of RatingComponent returns "0" for floats 0, 0.0; "0.<d>" for .<d>
                    // and "1" for float 1.0
                    // convert to float and compare to avoid false "Save Changes" prompt
                    let mut ok = false;
                    if to_float(&gamelist_val, &mut ok) != to_float(&editor_val, &mut ok) {
                        return true;
                    }
                } else {
                    // string compare
                    if gamelist_val != editor_val {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// `to_float(str, ok)`: C `strtof`, `ok` when the whole non-empty string
/// converted without range error.
fn to_float(s: &str, ok: &mut bool) -> f32 {
    // `str.c_str()` ends at the first NUL
    let c =
        std::ffi::CString::new(s.split('\0').next().unwrap_or("")).expect("no interior NUL left");
    let mut end: *mut libc::c_char = std::ptr::null_mut();
    // SAFETY: errno is thread-local; `c` is NUL terminated and `end` is a
    // valid out pointer, set by strtof to a position inside `c`.
    let (f, rest_empty, errno) = unsafe {
        *libc::__errno_location() = 0;
        let f = libc::strtof(c.as_ptr(), &mut end);
        (f, *end == 0, *libc::__errno_location())
    };
    *ok = !s.is_empty() && rest_empty && errno == 0;
    if !*ok {
        log::warn!(
            "Conversion of input string '{s}' to float failed or is incomplete. Return value: {}",
            ostream_float(f)
        );
    }
    f
}

/// `class GuiMetaDataEd`.
pub struct GuiMetaDataEd {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    subtitle: Rc<RefCell<TextComponent>>,
    header_grid: Rc<RefCell<ComponentGrid>>,
    list: Rc<RefCell<ComponentList>>,
    buttons: Rc<RefCell<ComponentGrid>>,

    inner: Rc<Inner>,
}

impl GuiMetaDataEd {
    /// `GuiMetaDataEd(window, md, mdd, scraperParams, header,
    /// saveCallback, deleteFunc)`: `md` is the file whose metadata is
    /// edited. `header` is unused, like in ES.
    pub fn new(
        md: &FileDataRef,
        mdd: &'static [MetaDataDecl],
        scraper_params: ScraperSearchParams,
        _header: &str,
        save_callback: Option<Callback>,
        delete_func: Option<Callback>,
    ) -> Self {
        let mut base = GuiComponentBase::new();
        let id = base.id();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 3)));

        base.add_child(background.clone());
        base.add_child(grid.clone());

        let header_grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 5)));

        let title = gui_component::make(TextComponent::with_text(
            "EDIT METADATA",
            Font::get(font_size_large() as i32, Font::get_default_path()),
            0x555555FF,
            Alignment::Center,
        ));
        let md_type = md.metadata.borrow().get_type();
        let tgt = if md_type == GameMetadata {
            "GAME"
        } else {
            "FOLDER"
        };
        let subt = tgt.to_owned()
            + ": "
            + &string_util::to_upper(&file_system_util::get_file_name(
                scraper_params.game.get_path(),
            ));
        let subtitle = gui_component::make(TextComponent::with_text(
            &subt,
            Font::get(font_size_small() as i32, Font::get_default_path()),
            0x777777FF,
            Alignment::Center,
        ));
        {
            let mut h = header_grid.borrow_mut();
            h.set_entry(title.clone(), Vec2i::new(0, 1), false, true);
            h.set_entry(subtitle.clone(), Vec2i::new(0, 3), false, true);
        }

        grid.borrow_mut()
            .set_entry(header_grid.clone(), Vec2i::new(0, 0), false, true);

        let list = ComponentList::new();
        grid.borrow_mut()
            .set_entry(list.clone(), Vec2i::new(0, 1), true, true);

        let screen_width = renderer::get_screen_width() as f32;
        let mut editors: Vec<ComponentRef> = Vec::new();

        // populate list
        for iter in mdd {
            // don't add statistics
            if iter.is_statistic {
                continue;
            }

            // create ed and add it (and any related components) to mMenu
            // ed's value will be set below
            let mut row = ComponentListRow::new();
            let mut lbl_txt = string_util::to_upper(iter.display_name);
            if iter.r#type == MetaDataType::MdDate {
                lbl_txt += &(" (".to_owned() + &DateTimeComponent::get_dateformat_tip() + ")");
            }
            let lbl = gui_component::make(TextComponent::with_text(
                &lbl_txt,
                Font::get(font_size_small() as i32, Font::get_default_path()),
                0x777777FF,
                Alignment::Left,
            ));
            row.add_element(lbl.clone(), true, true); // label

            let lbl_height = lbl.borrow().get_size().y;
            let ed: ComponentRef = match iter.r#type {
                MetaDataType::MdBool => {
                    let ed: ComponentRef = gui_component::make(SwitchComponent::new(false));
                    row.add_element(ed.clone(), false, true);
                    ed
                }
                MetaDataType::MdRating => {
                    let ed: ComponentRef = gui_component::make(RatingComponent::new());
                    let height = lbl_height * 0.71;
                    ed.borrow_mut().set_size(0.0, height);
                    row.add_element(ed.clone(), false, true);

                    let spacer = gui_component::make(BasicComponent::default());
                    spacer.borrow_mut().set_size(screen_width * 0.0025, 0.0);
                    row.add_element(spacer, false, true);

                    // pass input to the actual RatingComponent instead of the spacer
                    let target = ed.clone();
                    row.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
                        target.borrow_mut().input(config, input)
                    }));

                    ed
                }
                MetaDataType::MdDate => {
                    let ed: ComponentRef =
                        gui_component::make(DateTimeEditComponent::new(DisplayMode::Date));
                    row.add_element(ed.clone(), false, true);

                    let spacer = gui_component::make(BasicComponent::default());
                    spacer.borrow_mut().set_size(screen_width * 0.0025, 0.0);
                    row.add_element(spacer, false, true);

                    // pass input to the actual DateTimeEditComponent instead of the spacer
                    let target = ed.clone();
                    row.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
                        target.borrow_mut().input(config, input)
                    }));

                    ed
                }
                MetaDataType::MdTime => {
                    let ed: ComponentRef =
                        gui_component::make(DateTimeEditComponent::new(DisplayMode::RelativeToNow));
                    row.add_element(ed.clone(), false, true);
                    ed
                }
                // MD_MULTILINE_STRING and default
                _ => {
                    // MD_STRING
                    let ed: ComponentRef = gui_component::make(TextComponent::with_text(
                        "",
                        Font::get(font_size_small() as i32, FONT_PATH_LIGHT),
                        0x777777FF,
                        Alignment::Right,
                    ));
                    let height = lbl_height * 0.71;
                    ed.borrow_mut().set_size(0.0, height);
                    row.add_element(ed.clone(), true, true);

                    let spacer = gui_component::make(BasicComponent::default());
                    spacer.borrow_mut().set_size(screen_width * 0.005, 0.0);
                    row.add_element(spacer, false, true);

                    let bracket = gui_component::make(ImageComponent::new());
                    {
                        let mut b = bracket.borrow_mut();
                        b.set_image(":/arrow.svg", false);
                        let letter_height = lbl
                            .borrow()
                            .get_font()
                            .map_or(0.0, |f| f.get_letter_height());
                        b.set_resize_v(Vec2::new(0.0, letter_height));
                    }
                    row.add_element(bracket, false, true);

                    let multi_line = iter.r#type == MetaDataType::MdMultilineString;
                    let title = iter.display_prompt;
                    let value_target = ed.clone();
                    // ok callback (apply new value to ed)
                    let update_val: Rc<dyn Fn(&str)> =
                        Rc::new(move |new_val: &str| value_target.borrow_mut().set_value(new_val));
                    let popup_ed = ed.clone();
                    row.make_accept_input_handler(move || {
                        let value = popup_ed.borrow().get_value();
                        window::push_gui(gui_component::make(GuiTextEditPopup::new(
                            title,
                            &value,
                            update_val.clone(),
                            multi_line,
                        )));
                    });
                    ed
                }
            };

            list.borrow_mut().add_row(&row, false);
            ed.borrow_mut()
                .set_value(md.metadata.borrow().get(iter.key));
            editors.push(ed);
        }

        let inner = Rc::new(Inner {
            id,
            scraper_params: scraper_params.clone(),
            editors,
            meta_data_decl: mdd,
            meta_data: md.clone(),
            saved_callback: save_callback,
            delete_func,
        });

        let mut buttons = Vec::new();

        if md_type == GameMetadata
            && !scraper_params
                .system
                .has_platform_id(PlatformId::PlatformIgnore)
        {
            let this = inner.clone();
            buttons.push(gui_component::make(ButtonComponent::new(
                "SCRAPE",
                "scrape",
                Some(Rc::new(move || this.fetch())),
            )));
        }

        let save_this = inner.clone();
        buttons.push(gui_component::make(ButtonComponent::new(
            "SAVE",
            "save",
            Some(Rc::new(move || {
                save_this.save();
                // delete this
                window::remove_gui(id);
            })),
        )));
        buttons.push(gui_component::make(ButtonComponent::new(
            "CANCEL",
            "cancel",
            Some(Rc::new(move || window::remove_gui(id))),
        )));

        if inner.delete_func.is_some() {
            let delete_this = inner.clone();
            let delete_file_and_self: Rc<dyn Fn()> = Rc::new(move || {
                if let Some(delete) = &delete_this.delete_func {
                    delete();
                }
                // delete this
                window::remove_gui(id);
            });
            let delete_btn_func = move || {
                window::push_gui(gui_component::make(GuiMsgBox::new_ex(
                    "THIS WILL DELETE THE ACTUAL GAME FILE(S)!\nARE YOU SURE?",
                    "YES",
                    Some(delete_file_and_self.clone()),
                    "NO",
                    None,
                    "",
                    None,
                )));
            };
            buttons.push(gui_component::make(ButtonComponent::new(
                "DELETE",
                "delete",
                Some(Rc::new(delete_btn_func)),
            )));
        }

        let button_grid = make_button_grid(&buttons);
        grid.borrow_mut()
            .set_entry(button_grid.clone(), Vec2i::new(0, 2), true, false);

        let mut gui = Self {
            base,
            background,
            grid,
            title,
            subtitle,
            header_grid,
            list,
            buttons: button_grid,
            inner,
        };

        // resize + center
        let width = renderer::get_screen_height()
            .min((renderer::get_screen_width() as f32 * 0.90) as i32) as f32;
        gui.set_size(width, renderer::get_screen_height() as f32 * 0.82);
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
        gui
    }

    /// `mEditors`.
    pub fn editors(&self) -> &[ComponentRef] {
        &self.inner.editors
    }

    /// `mList`.
    pub fn list(&self) -> &Rc<RefCell<ComponentList>> {
        &self.list
    }

    /// `mButtons`.
    pub fn button_grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.buttons
    }

    /// `mSubtitle` text.
    pub fn subtitle(&self) -> String {
        self.subtitle.borrow().text().to_owned()
    }

    /// `hasChanges`.
    pub fn has_changes(&self) -> bool {
        self.inner.has_changes()
    }
}

/// `text->getFont()->getLetterHeight()`.
fn letter_height(text: &Rc<RefCell<TextComponent>>) -> f32 {
    text.borrow()
        .get_font()
        .map_or(0.0, |f| f.get_letter_height())
}

impl GuiComponent for GuiMetaDataEd {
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

        self.grid.borrow_mut().set_size_v(size);

        let title_height = letter_height(&self.title);
        let subtitle_height = letter_height(&self.subtitle);
        let title_subtitle_spacing = size.y * 0.03;

        let buttons_height = self.buttons.borrow().get_size().y;
        {
            let mut grid = self.grid.borrow_mut();
            grid.set_row_height_perc(
                0,
                (title_height + title_subtitle_spacing + subtitle_height + title_vert_padding())
                    / size.y,
                true,
            );
            grid.set_row_height_perc(2, buttons_height / size.y, true);
        }

        let mut header = self.header_grid.borrow_mut();
        let header_height = header.get_size().y;
        header.set_row_height_perc(1, title_height / header_height, true);
        header.set_row_height_perc(2, title_subtitle_spacing / header_height, true);
        header.set_row_height_perc(3, subtitle_height / header_height, true);
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        // GuiComponent::input
        for c in &self.base.children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }

        let is_start = config.is_mapped_to("start", input);
        if input.value != 0 && (config.is_mapped_to("b", input) || is_start) {
            self.inner.close(is_start);
            return true;
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.grid.borrow_mut().get_help_prompts();
        prompts.push(("b".to_owned(), "back".to_owned()));
        prompts.push(("start".to_owned(), "close".to_owned()));
        prompts
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::app::components::scraper_search_component::tests::{png, screenscraper_game};
    use crate::app::file_filter_index::FilterIndexType;
    use crate::app::guis::test_util::{self, A, B, DOWN, Fixture, RIGHT, START};
    use crate::app::scrapers::scraper::test_util::TestServer;
    use crate::app::scrapers::screen_scraper::test_api_url;
    use crate::core::components::i_list::IListComponent;
    use crate::core::settings;

    type Log = Rc<RefCell<Vec<String>>>;

    fn open(game: &FileDataRef, delete: bool, log: &Log) -> Rc<RefCell<GuiMetaDataEd>> {
        // the ViewController's place
        window::push_gui(gui_component::make(BasicComponent::default()));
        let params = ScraperSearchParams {
            system: game.get_system(),
            game: game.clone(),
            name_override: String::new(),
        };
        let saved = log.clone();
        let deleted = log.clone();
        let mdd = game.metadata.borrow().get_mdd();
        let gui = gui_component::make(GuiMetaDataEd::new(
            game,
            mdd,
            params,
            "unused",
            Some(Rc::new(move || saved.borrow_mut().push("saved".to_owned()))),
            delete.then(|| -> Callback {
                Rc::new(move || deleted.borrow_mut().push("deleted".to_owned()))
            }),
        ));
        window::push_gui(gui.clone());
        window::flush_deferred();
        gui
    }

    fn labels(gui: &Rc<RefCell<GuiMetaDataEd>>) -> Vec<String> {
        let gui = gui.borrow();
        let list = gui.list().borrow();
        list.ilist()
            .entries
            .iter()
            .map(|e| {
                let c = e.data.elements[0].component.borrow();
                c.as_any()
                    .downcast_ref::<TextComponent>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .collect()
    }

    fn values(gui: &Rc<RefCell<GuiMetaDataEd>>) -> Vec<String> {
        gui.borrow()
            .editors()
            .iter()
            .map(|e| e.borrow().get_value())
            .collect()
    }

    fn buttons(gui: &Rc<RefCell<GuiMetaDataEd>>) -> Vec<String> {
        let gui = gui.borrow();
        let grid = gui.button_grid().borrow();
        (0..grid.base().get_child_count())
            .map(|i| {
                let b = grid.base().get_child(i).borrow();
                b.as_any()
                    .downcast_ref::<ButtonComponent>()
                    .unwrap()
                    .get_text()
                    .to_owned()
            })
            .collect()
    }

    fn top_msg() -> Option<String> {
        let top = window::peek_gui()?;
        let top = top.borrow();
        let msg = top.as_any().downcast_ref::<GuiMsgBox>()?;
        Some(msg.msg().borrow().text().to_owned())
    }

    /// Moves from the first row to the buttons.
    fn to_buttons(gui: &Rc<RefCell<GuiMetaDataEd>>, cfg: &InputConfig) {
        let rows = gui.borrow().list().borrow().size();
        for _ in 0..rows {
            test_util::press(cfg, DOWN);
        }
        assert_eq!(gui.borrow().grid.borrow().cursor(), Vec2i::new(0, 2));
    }

    #[test]
    fn rows_editors_and_buttons() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Zelda.nes", "rpg/Mother.nes"]);
        let root = system.get_root_folder();
        let zelda = test_util::child(root, "Zelda");
        zelda.metadata.borrow_mut().set("rating", "0.7");
        zelda.metadata.borrow_mut().set("favorite", "true");
        let log = Log::default();

        let gui = open(&zelda, true, &log);
        assert_eq!(gui.borrow().subtitle(), "GAME: ZELDA.NES");
        assert_eq!(
            labels(&gui),
            [
                "NAME",
                "SORTNAME",
                "DESCRIPTION",
                "IMAGE",
                "VIDEO",
                "MARQUEE",
                "THUMBNAIL",
                "RATING",
                "RELEASE DATE (MM/DD/YYYY)",
                "DEVELOPER",
                "PUBLISHER",
                "GENRE",
                "PLAYERS",
                "FAVORITE",
                "HIDDEN",
                "KIDGAME"
            ]
        );
        let v = values(&gui);
        assert_eq!(v[0], "Zelda");
        assert_eq!(v[7], "0.7");
        assert_eq!(
            v[9..],
            [
                "unknown", "unknown", "unknown", "1", "true", "false", "false"
            ]
        );
        assert_eq!(buttons(&gui), ["SCRAPE", "SAVE", "CANCEL", "DELETE"]);
        // ES's size, centered
        assert_eq!(gui.borrow().get_size(), Vec2::new(720.0, 720.0 * 0.82));
        assert_eq!(
            gui.borrow().get_position(),
            Vec3::new(280.0, (720.0 - 720.0 * 0.82) / 2.0, 0.0)
        );
        let p = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let prompts = gui.borrow_mut().get_help_prompts();
        assert_eq!(
            prompts[prompts.len() - 2..],
            [p("b", "back"), p("start", "close")]
        );
        test_util::clear_stack();

        // a folder: its own fields, no scraping, no delete
        let rpg = test_util::child(root, "rpg");
        let gui = open(&rpg, false, &log);
        assert_eq!(gui.borrow().subtitle(), "FOLDER: RPG");
        assert_eq!(labels(&gui).len(), 12);
        assert!(!labels(&gui).iter().any(|l| l.starts_with("RELEASE")));
        assert_eq!(buttons(&gui), ["SAVE", "CANCEL"]);
        // no scraping for "ignore" systems either
        test_util::clear_stack();
        let tools = fx.system("tools", &[PlatformId::PlatformIgnore], &["Tool.nes"]);
        let gui = open(
            &test_util::child(tools.get_root_folder(), "Tool"),
            false,
            &log,
        );
        assert_eq!(buttons(&gui), ["SAVE", "CANCEL"]);
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn editing_and_saving() {
        let fx = Fixture::new();
        settings::set_string("SaveGamelistsMode", "always");
        let system = fx.system("nes", &[], &["Zelda.nes"]);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let log = Log::default();
        let cfg = test_util::keyboard();
        let gui = open(&zelda, false, &log);
        let popup_multi_line = || {
            let top = window::peek_gui().unwrap();
            let top = top.borrow();
            let popup = top.as_any().downcast_ref::<GuiTextEditPopup>().unwrap();
            (popup.text().borrow().get_value(), popup.is_multi_line())
        };

        // the name: a text popup
        test_util::press(&cfg, A);
        assert_eq!(popup_multi_line(), ("Zelda".to_owned(), false));
        test_util::press(&cfg, A);
        window::text_input(" II");
        test_util::press(&cfg, A);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert_eq!(values(&gui)[0], "Zelda II");
        // nothing saved yet
        assert_eq!(zelda.metadata.borrow().get("name"), "Zelda");

        // the description is multi-line
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert_eq!(popup_multi_line(), (String::new(), true));
        test_util::press(&cfg, B);

        // favorite: a switch
        for _ in 2..13 {
            test_util::press(&cfg, DOWN);
        }
        test_util::press(&cfg, A);
        assert_eq!(values(&gui)[13], "true");

        // SAVE
        for _ in 13..16 {
            test_util::press(&cfg, DOWN);
        }
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(*log.borrow(), ["saved"]);
        assert_eq!(test_util::ext::take_log(), ["refresh collections Zelda II"]);
        assert_eq!(zelda.metadata.borrow().get("name"), "Zelda II");
        assert_eq!(zelda.metadata.borrow().get("favorite"), "true");
        // re-indexed
        {
            let idx = system.get_index().borrow();
            let favorites = idx.all_index_keys(FilterIndexType::FavoritesFilter);
            assert_eq!(favorites.get("TRUE"), Some(&1));
            assert_eq!(favorites.get("FALSE"), None);
        }
        // SaveGamelistsMode "always"
        let gamelist = std::fs::read_to_string(format!(
            "{}/.emulationstation/gamelists/nes/gamelist.xml",
            fx.home
        ))
        .unwrap();
        assert!(gamelist.contains("<name>Zelda II</name>"));
    }

    #[test]
    fn closing_asks_to_save_changes() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Zelda.nes"]);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        zelda
            .metadata
            .borrow_mut()
            .set("releasedate", "19860221T000000");
        // ES writes ratings like "0.0"; the editor says "0": no change
        zelda.metadata.borrow_mut().set("rating", "0.0");
        let log = Log::default();
        let cfg = test_util::keyboard();

        // no change: B closes
        let gui = open(&zelda, false, &log);
        assert!(!gui.borrow().has_changes());
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
        test_util::clear_stack();

        // ES quirk: an unset release date reads back as a date: a change
        zelda
            .metadata
            .borrow_mut()
            .set("releasedate", "not-a-date-time");
        let gui = open(&zelda, false, &log);
        assert!(gui.borrow().has_changes());
        zelda
            .metadata
            .borrow_mut()
            .set("releasedate", "19860221T000000");
        test_util::clear_stack();

        // a change, then B: NO closes without saving
        let gui = open(&zelda, false, &log);
        gui.borrow().editors()[13].borrow_mut().set_value("true");
        test_util::press(&cfg, B);
        assert_eq!(top_msg().unwrap(), "SAVE CHANGES?");
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(zelda.metadata.borrow().get("favorite"), "false");
        assert!(log.borrow().is_empty());
        test_util::clear_stack();

        // START with a change: YES saves and closes everything above the
        // bottom GUI (the ViewController)
        let gui = open(&zelda, false, &log);
        let bottom = window::gui_stack()[0].borrow().id();
        gui.borrow().editors()[13].borrow_mut().set_value("true");
        test_util::press(&cfg, START);
        assert_eq!(top_msg().unwrap(), "SAVE CHANGES?");
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(window::peek_gui_id(), Some(bottom));
        assert_eq!(zelda.metadata.borrow().get("favorite"), "true");
        assert_eq!(*log.borrow(), ["saved"]);
    }

    #[test]
    fn delete_asks_for_confirmation() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Zelda.nes"]);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let log = Log::default();
        let cfg = test_util::keyboard();
        let gui = open(&zelda, true, &log);
        to_buttons(&gui, &cfg);
        for _ in 0..3 {
            test_util::press(&cfg, RIGHT);
        }
        test_util::press(&cfg, A);
        assert_eq!(
            top_msg().unwrap(),
            "THIS WILL DELETE THE ACTUAL GAME FILE(S)!\nARE YOU SURE?"
        );
        // NO
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 2);
        // YES
        test_util::press(&cfg, A);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(*log.borrow(), ["deleted"]);
    }

    #[test]
    fn scraping_fills_the_editors() {
        let fx = Fixture::new();
        let images = TestServer::start(vec![("/img.png".to_owned(), png())]);
        let api = TestServer::start(vec![(
            "/api2/jeuInfos.php".to_owned(),
            screenscraper_game(&images.base, "Sonic The Hedgehog"),
        )]);
        test_api_url::set(Some(format!("{}/api2", api.base)));
        let system = fx.system("megadrive", &[PlatformId::SegaMegaDrive], &["Sonic.zip"]);
        let sonic = test_util::child(system.get_root_folder(), "Sonic");
        let log = Log::default();
        let cfg = test_util::keyboard();
        let gui = open(&sonic, false, &log);
        to_buttons(&gui, &cfg);
        test_util::press(&cfg, A); // SCRAPE
        let scraper = window::peek_gui().unwrap();
        assert!(scraper.borrow().as_any().is::<GuiGameScraper>());
        let start = Instant::now();
        let ready = || {
            let s = scraper.borrow();
            let s = s.as_any().downcast_ref::<GuiGameScraper>().unwrap();
            let size = s.search().borrow().result_list().borrow().size();
            size == 1
        };
        while !ready() {
            window::update(16);
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(2));
        }
        test_util::press(&cfg, A);
        while window::get_gui_stack_size() == 3 {
            window::update(16);
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(2));
        }
        let v = values(&gui);
        assert_eq!(v[0], "Sonic The Hedgehog");
        assert!(v[3].ends_with("/downloaded_images/megadrive/Sonic-image.png"));
        assert_eq!(v[9], "Sonic Team");
        assert_eq!(v[12], "2");
        // not saved until SAVE
        assert_eq!(sonic.metadata.borrow().get("name"), "Sonic");
        assert!(gui.borrow().has_changes());
        test_api_url::set(None);
    }
}
