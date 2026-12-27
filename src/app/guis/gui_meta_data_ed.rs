//! Port of `es-app/src/guis/GuiMetaDataEd.{h,cpp}`: the metadata editor of
//! a game or folder (one editor per non-statistic metadata field), with
//! the scrape, save, cancel and delete buttons.
//!
//! ES's `MetaDataList* md` is `&file->metadata`; here the [`FileDataRef`]
//! whose `metadata` it is. What the button and message box callbacks use
//! (`this` in ES: the editors, the metadata, the callbacks) is shared with
//! them through `Inner`; `delete this` is [`window::remove_gui`].
//!
//! # Batocera
//!
//! Re-implemented from Batocera's behavior, ES's rows and look kept:
//!
//! * media paths are file browser rows ([`GuiFileBrowser`]), shown
//!   relative to the system's folder; a file picked outside it can be
//!   copied next to the game's media on save;
//! * after ES's rows, Batocera's metadata: TAGS (the user tags,
//!   [`file_tag`]), GENRES (the genre tree, [`genres`]), the other media,
//!   game family, arcade system, languages, region (a folder gets its
//!   tags, media and hidden flag);
//! * scraping keeps the favorite, hidden and kid game flags, a rating the
//!   scraper does not give and the media it has none of.
//!
//! The genre ids are computed from the `genre` text when the editor opens
//! (in memory: the game is not marked changed).

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::components::rating_component::RatingComponent;
use crate::app::file_data::FileDataRef;
use crate::app::file_tag;
use crate::app::genres;
use crate::app::guis::gui_file_browser::{FileTypes, GuiFileBrowser, OkCallback};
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
use crate::core::components::menu_component::{
    MenuFrameShader, make_button_grid, title_vert_padding,
};
use crate::core::components::menu_theme::{
    MenuTheme, full_screen_menus, menu_small_text, menu_theme,
};
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, BasicComponent, ComponentId, ComponentRef, GuiComponent, GuiComponentBase,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, FONT_PATH_LIGHT, Font, font_size_small};
use crate::core::utils::time_util::DateTime;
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
    crate::core::utils::c_num::ostream_float(value)
}

/// The keys of Batocera's metadata a folder's editor shows (Batocera's
/// `visibleForFolder`).
const FOLDER_EXTRA_KEYS: [&str; 9] = [
    "hidden",
    "tags",
    "fanart",
    "titleshot",
    "manual",
    "magazine",
    "map",
    "bezel",
    "boxback",
];

/// How an editor's value maps to the metadata.
enum EditorKind {
    /// ES's editors: the component's value is the metadata value.
    Value,
    /// A media path (file browser row): shown relative to the system's
    /// folder, stored absolute (as ES stores paths).
    Path,
    /// TAGS: the tag names selected, joined with `,`.
    Tags(Rc<RefCell<OptionListComponent<String>>>),
    /// GENRES: the genre ids selected, joined with `,`.
    Genres(Rc<RefCell<OptionListComponent<String>>>),
}

/// One editor (`mEditors[i]` with its tag).
struct Editor {
    key: &'static str,
    r#type: MetaDataType,
    kind: EditorKind,
    comp: ComponentRef,
}

/// Whether two values of a date editor are the same date (the stored
/// value read back as the editor reads it).
///
/// ES bug fixed: an unset release date (`not-a-date-time`) reads back
/// from the date editor as a date, so closing the editor always asked
/// "SAVE CHANGES?" and saving wrote that date (1970) into the gamelist.
fn same_date(stored: &str, edited: &str) -> bool {
    DateTime::from_iso_string(stored).get_iso_string() == edited
}

/// The members ES's lambdas reach through `this`.
struct Inner {
    id: ComponentId,

    scraper_params: ScraperSearchParams,

    editors: Vec<Editor>,

    /// The file whose `metadata` is ES's `mMetaData`.
    meta_data: FileDataRef,
    saved_callback: Option<Callback>,
    delete_func: Option<Callback>,

    /// `getRelativeRootPath()`: the system's folder, which media paths
    /// are shown relative to.
    relative_root: String,

    /// Batocera's `mScrappedPk2`: the pad-to-key profile of the last
    /// result fetched, imported on save.
    scraped_p2k: RefCell<String>,
}

impl Inner {
    /// The metadata value an editor holds (`ed->getValue()`).
    fn value_of(&self, ed: &Editor) -> String {
        match &ed.kind {
            EditorKind::Value => ed.comp.borrow().get_value(),
            EditorKind::Path => {
                let shown = ed.comp.borrow().get_value();
                if shown.is_empty() {
                    shown
                } else {
                    file_system_util::resolve_relative_path(&shown, &self.relative_root, true, true)
                }
            }
            EditorKind::Tags(list) | EditorKind::Genres(list) => {
                let selected = list.borrow().get_selected_objects();
                let names: Vec<&str> = selected.iter().map(String::as_str).collect();
                file_tag::join_names(&names)
            }
        }
    }

    /// The stored value an editor shows.
    fn stored_value(&self, ed: &Editor) -> String {
        self.meta_data.metadata.borrow().get(ed.key).to_owned()
    }

    /// The text a path editor shows for a stored path (Batocera: relative
    /// to the system's folder).
    fn shown_path(&self, path: &str) -> String {
        if path.is_empty() {
            return String::new();
        }
        file_system_util::create_relative_path(path, &self.relative_root, true, true)
    }

    /// The paths picked outside the system's folder (Batocera's
    /// `externalFilesToCopy`): the shown values.
    fn external_files(&self) -> Vec<String> {
        let mut files = Vec::new();
        for ed in &self.editors {
            if !matches!(ed.kind, EditorKind::Path) {
                continue;
            }
            let val = ed.comp.borrow().get_value();
            if val.is_empty() {
                continue;
            }
            let abs = self.value_of(ed);
            let cur = self.stored_value(ed);
            if abs != cur && !string_util::starts_with(&abs, &self.relative_root) {
                files.push(val);
            }
        }
        files
    }

    /// `save`: asks first whether files picked outside the system's folder
    /// are to be copied next to the game's media (YES, NO, CANCEL), then
    /// saves and runs `then` (which closes the editor); CANCEL leaves it
    /// open.
    fn save(self: &Rc<Self>, then: Rc<dyn Fn()>) {
        let external = self.external_files();
        if external.is_empty() {
            self.perform_save(&[]);
            then();
            return;
        }

        let (yes, yes_then, no, no_then) = (self.clone(), then.clone(), self.clone(), then);
        window::push_gui(gui_component::make(GuiMsgBox::new_ex(
            tr(
                "SOME FILES YOU LINKED ARE LOCATED OUTSIDE THE GAMELIST PATH.\nDO YOU WANT TO USE A COPY OF THESE FILES RELATIVE TO THE GAMELIST ?",
            ),
            tr("YES"),
            Some(Rc::new(move || {
                yes.perform_save(&external);
                yes_then();
            })),
            tr("NO"),
            Some(Rc::new(move || {
                no.perform_save(&[]);
                no_then();
            })),
            tr("CANCEL"),
            None,
        )));
    }

    /// Batocera's `getSaveAsPath(game, key, extension)`: where a copied
    /// media file goes, `<system folder>/<images|videos|manuals|magazines>/
    /// <rom name>-<suffix><extension>`.
    fn copy_destination(&self, key: &str, extension: &str) -> String {
        let (suffix, folder) = match key {
            "thumbnail" => ("thumb", "images"),
            "marquee" => ("marquee", "images"),
            "video" => ("video", "videos"),
            "fanart" => ("fanart", "images"),
            "boxback" => ("boxback", "images"),
            "titleshot" => ("titleshot", "images"),
            "manual" => ("manual", "manuals"),
            "magazine" => ("magazine", "magazines"),
            "map" => ("map", "images"),
            "bezel" => ("bezel", "images"),
            _ => ("image", "images"),
        };
        let mut path = self.relative_root.clone() + "/" + folder + "/";
        if !file_system_util::exists(&path) {
            file_system_util::create_directory(&path);
        }
        path += &(file_system_util::get_stem(self.scraper_params.game.get_path())
            + "-"
            + suffix
            + extension);
        path
    }

    /// The body of `save` (Batocera's `performSave`): `files_to_copy` are
    /// the shown values of the paths to copy first.
    fn perform_save(&self, files_to_copy: &[String]) {
        // remove game from index
        self.scraper_params
            .system
            .get_index()
            .borrow_mut()
            .remove_from_index(&self.scraper_params.game);

        let old_genre = self.meta_data.metadata.borrow().get("genre").to_owned();
        let old_favorite = self.favorite();
        let mut genres_edited = false;

        // there may be less editfields than metadata entries as
        // statistic md fields are not shown to the user.
        // md statistic fields are not necessarily at the end of the md list
        for ed in &self.editors {
            let mut value = self.value_of(ed);
            let mut md = self.meta_data.metadata.borrow_mut();
            match &ed.kind {
                EditorKind::Genres(list) => {
                    if value != md.get(ed.key) {
                        let ids = list.borrow().get_selected_objects();
                        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                        md.set("genre", genres::genre_string_from_ids(&ids, false));
                        md.set(ed.key, value);
                        genres_edited = true;
                    }
                    continue;
                }
                EditorKind::Tags(_) => {
                    if value != md.get(ed.key) {
                        md.set(ed.key, value);
                    }
                    continue;
                }
                EditorKind::Path => {
                    let shown = ed.comp.borrow().get_value();
                    if !value.is_empty() && files_to_copy.contains(&shown) {
                        let dest =
                            self.copy_destination(ed.key, &file_system_util::get_extension(&value));
                        if std::fs::copy(&value, &dest).is_ok() {
                            value = dest;
                        } else {
                            log::error!("Could not copy \"{value}\" to \"{dest}\"");
                        }
                    }
                }
                EditorKind::Value => {
                    if ed.r#type == MetaDataType::MdDate && same_date(md.get(ed.key), &value) {
                        continue;
                    }
                }
            }
            md.set(ed.key, value);
        }

        // the genre text changed (ES's row, or a scrape): its ids are
        // computed again
        {
            let mut md = self.meta_data.metadata.borrow_mut();
            if !genres_edited && md.get_type() == GameMetadata && md.get("genre") != old_genre {
                md.set(genres::GENRE_IDS_KEY, "");
                genres::convert_genre_to_genre_ids(&mut md);
            }
        }

        // enter game in index
        self.scraper_params
            .system
            .get_index()
            .borrow_mut()
            .add_to_index(&self.scraper_params.game);
        crate::app::keyboard_mapping::game_import_p2k(
            &self.scraper_params.game,
            &self.scraped_p2k.borrow(),
        );

        if let Some(saved) = &self.saved_callback {
            saved();
        }

        // update respective Collection Entries
        ext::refresh_collection_systems(&self.scraper_params.game);

        self.scraper_params.system.on_meta_data_save_point();
        crate::app::gamelist::save_to_gamelist_recovery(&self.scraper_params.game);

        // MiSTerStation: Main's favorites follow ES's flag
        if self.favorite() != old_favorite {
            crate::app::guis::gui_mister_favorite::favorite_changed(&self.scraper_params.game);
        }
    }

    /// Whether the edited file is a favorite.
    fn favorite(&self) -> bool {
        self.meta_data.metadata.borrow().get_opt("favorite") == Some("true")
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
    ///
    /// Batocera: the favorite and hidden flags (and here the kid game
    /// flag, which no scraper gives either) are kept, as are a rating the
    /// result has none of and the media it has none of; the tags and genre
    /// ids are left to the user (the genre ids follow the scraped genre on
    /// save).
    fn fetch_done(&self, result: &ScraperSearchResult) {
        for ed in &self.editors {
            if matches!(ed.key, "favorite" | "hidden" | "kidgame") {
                continue;
            }
            if ed.key == "rating" && result.mdl.get_float("rating") < 0.0 {
                continue;
            }
            match &ed.kind {
                EditorKind::Tags(_) | EditorKind::Genres(_) => {}
                EditorKind::Path => {
                    let value = result.mdl.get(ed.key);
                    if !value.is_empty() {
                        ed.comp.borrow_mut().set_value(&self.shown_path(value));
                    }
                }
                EditorKind::Value => {
                    ed.comp.borrow_mut().set_value(result.mdl.get(ed.key));
                }
            }
        }
        *self.scraped_p2k.borrow_mut() = result.p2k.clone();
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
                tr("SAVE CHANGES?"),
                tr("YES"),
                Some(Rc::new(move || {
                    this.save(save_and_close.clone());
                })),
                tr("NO"),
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
        // find out if the user made any changes
        for ed in &self.editors {
            let gamelist_val = self.stored_value(ed);
            let editor_val = self.value_of(ed);
            if ed.key == "rating" {
                // needed to catch "0", "0.0" or ".<d>" (and "1.0") from gamelist string rating
                // getValue() of RatingComponent returns "0" for floats 0, 0.0; "0.<d>" for .<d>
                // and "1" for float 1.0
                // convert to float and compare to avoid false "Save Changes" prompt
                let mut ok = false;
                if to_float(&gamelist_val, &mut ok) != to_float(&editor_val, &mut ok) {
                    return true;
                }
            } else if ed.r#type == MetaDataType::MdDate {
                if !same_date(&gamelist_val, &editor_val) {
                    return true;
                }
            } else {
                // string compare
                if gamelist_val != editor_val {
                    return true;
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
    let c_len = s.find('\0').unwrap_or(s.len());
    let parsed = crate::core::utils::c_num::strtof(s);
    let f = parsed.value;
    *ok = !s.is_empty() && parsed.consumed == c_len && !parsed.erange;
    if !*ok {
        log::warn!(
            "Conversion of input string '{s}' to float failed or is incomplete. Return value: {}",
            ostream_float(f)
        );
    }
    f
}

/// The font of the editor's labels and values: `Font::get(FONT_SIZE_SMALL,
/// path)`, Batocera's menu theme `Text.font` with a `batocera` theme.
fn row_font(theme: &MenuTheme, path: &str) -> Rc<Font> {
    if theme.themed {
        theme.text_font()
    } else {
        Font::get(font_size_small() as i32, path)
    }
}

/// A row label of the editor (`Font::get(FONT_SIZE_SMALL)`, `0x777777FF`;
/// Batocera: the menu theme's text font and color).
fn row_label(text: &str) -> Rc<RefCell<TextComponent>> {
    let theme = menu_theme();
    gui_component::make(TextComponent::with_text(
        text,
        row_font(&theme, Font::get_default_path()),
        theme.text_color,
        Alignment::start(),
    ))
}

/// The value text, spacer and arrow of a text or path row; returns the
/// value component.
fn add_value_with_arrow(
    row: &mut ComponentListRow,
    lbl: &Rc<RefCell<TextComponent>>,
    screen_width: f32,
) -> ComponentRef {
    let lbl_height = lbl.borrow().get_size().y;
    let theme = menu_theme();
    let ed: ComponentRef = gui_component::make(TextComponent::with_text(
        "",
        row_font(&theme, FONT_PATH_LIGHT),
        theme.text_color,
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
        // Batocera: the menu theme's arrow, tinted on the selected row
        b.set_image(&theme.icon_arrow, false);
        let letter_height = lbl
            .borrow()
            .get_font()
            .map_or(0.0, |f| f.get_letter_height());
        b.set_resize_v(Vec2::new(0.0, letter_height));
    }
    row.add_element(bracket, false, true);
    ed
}

/// `class GuiMetaDataEd`.
pub struct GuiMetaDataEd {
    base: GuiComponentBase,

    background: Rc<RefCell<NinePatchComponent>>,
    grid: Rc<RefCell<ComponentGrid>>,

    title: Rc<RefCell<TextComponent>>,
    subtitle: Rc<RefCell<TextComponent>>,
    header_grid: Rc<RefCell<ComponentGrid>>,
    #[cfg(test)]
    list: Rc<RefCell<ComponentList>>,
    buttons: Rc<RefCell<ComponentGrid>>,

    inner: Rc<Inner>,
    /// Batocera: the menu theme's `menuShader` under the frame.
    menu_shader: MenuFrameShader,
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
        // Batocera: the menu theme's frame, title and small text (ES's by
        // default)
        let theme = menu_theme();
        let background = gui_component::make(NinePatchComponent::new(":/frame.png"));
        theme.apply_frame(&mut background.borrow_mut());
        let grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 3)));

        base.add_child(background.clone());
        base.add_child(grid.clone());

        let header_grid = gui_component::make(ComponentGrid::new(Vec2i::new(1, 5)));

        let title = gui_component::make(TextComponent::with_text(
            tr("EDIT METADATA"),
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        ));
        let md_type = md.metadata.borrow().get_type();
        let tgt = tr(if md_type == GameMetadata {
            "GAME"
        } else {
            "FOLDER"
        });
        let subt = tgt.to_owned()
            + ": "
            + &string_util::to_upper(&file_system_util::get_file_name(
                scraper_params.game.get_path(),
            ));
        let subtitle = menu_small_text(&subt, Alignment::Center);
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

        // the genre ids, computed from the genre text if needed (in
        // memory only)
        if md_type == GameMetadata {
            let mut metadata = md.metadata.borrow_mut();
            if metadata.get(genres::GENRE_IDS_KEY).is_empty()
                && !metadata.get(genres::GENRE_KEY).is_empty()
            {
                genres::convert_genre_to_genre_ids(&mut metadata);
            }
        }

        let screen_width = renderer::get_screen_width() as f32;
        let relative_root = scraper_params
            .game
            .get_source_file_data()
            .storage_root()
            .to_owned();
        let shown_path = |path: &str| {
            if path.is_empty() {
                String::new()
            } else {
                file_system_util::create_relative_path(path, &relative_root, true, true)
            }
        };
        let mut editors: Vec<Editor> = Vec::new();

        // ES's rows, then Batocera's
        let sparse = md.metadata.borrow().get_sparse_mdd();
        let extra = sparse.iter().copied().filter(|d| {
            !d.is_statistic && (md_type == GameMetadata || FOLDER_EXTRA_KEYS.contains(&d.key))
        });

        // populate list
        for iter in mdd.iter().chain(extra) {
            // don't add statistics
            if iter.is_statistic {
                continue;
            }

            // create ed and add it (and any related components) to mMenu
            // ed's value will be set below
            let mut row = ComponentListRow::new();

            if iter.key == "tags" || iter.key == genres::GENRE_IDS_KEY {
                let is_tags = iter.key == "tags";
                let label = if is_tags { tr("TAGS") } else { tr("GENRES") };
                let list_comp = OptionListComponent::<String>::new(label, true);
                {
                    let metadata = md.metadata.borrow();
                    let selected = file_tag::selected_names(metadata.get(iter.key));
                    let mut l = list_comp.borrow_mut();
                    if is_tags {
                        for tag in file_tag::values() {
                            l.add(
                                &file_tag::editor_label(tag),
                                tag.name.to_owned(),
                                selected.contains(&tag.name),
                            );
                        }
                    } else {
                        for genre in genres::get_game_genres() {
                            let id = genre.id.to_string();
                            let mut name = genre.get_localized_name().to_owned();
                            if genre.has_parent() {
                                name = "      ".to_owned() + &name;
                            }
                            let is_selected = selected.contains(&id.as_str());
                            l.add(&name, id, is_selected);
                        }
                    }
                }
                row.add_element(row_label(label), true, true);
                row.add_element(list_comp.clone(), false, true);
                list.borrow_mut().add_row(&row, false);
                let kind = if is_tags {
                    EditorKind::Tags(list_comp.clone())
                } else {
                    EditorKind::Genres(list_comp.clone())
                };
                editors.push(Editor {
                    key: iter.key,
                    r#type: iter.r#type,
                    kind,
                    comp: list_comp,
                });
                continue;
            }

            let mut lbl_txt = string_util::to_upper(tr(iter.display_name));
            if iter.r#type == MetaDataType::MdDate {
                lbl_txt += &(" (".to_owned() + &DateTimeComponent::get_dateformat_tip() + ")");
            }
            let lbl = row_label(&lbl_txt);
            row.add_element(lbl.clone(), true, true); // label

            let lbl_height = lbl.borrow().get_size().y;
            let mut kind = EditorKind::Value;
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
                MetaDataType::MdPath => {
                    // Batocera: a file browser in the file's folder
                    kind = EditorKind::Path;
                    let ed = add_value_with_arrow(&mut row, &lbl, screen_width);

                    let types = match iter.key {
                        "video" => FileTypes::VIDEO,
                        "manual" | "magazine" | "map" => FileTypes::IMAGES | FileTypes::MANUALS,
                        "parent" => FileTypes::FILES,
                        _ => FileTypes::IMAGES,
                    };
                    let root = relative_root.clone();
                    let value_target = ed.clone();
                    let update_val: OkCallback = Rc::new(move |new_val: &str| {
                        let val =
                            file_system_util::create_relative_path(new_val, &root, true, true);
                        value_target.borrow_mut().set_value(&val);
                    });
                    let root = relative_root.clone();
                    let browse_ed = ed.clone();
                    let title = tr(iter.display_name).to_owned() + " - " + &md.get_name();
                    // a game of the system, from the system's folder
                    let is_parent = iter.key == "parent";
                    let extensions = if is_parent {
                        scraper_params.system.get_extensions().to_vec()
                    } else {
                        Vec::new()
                    };
                    row.make_accept_input_handler(move || {
                        let mut file_path = browse_ed.borrow().get_value();
                        if !file_path.is_empty() {
                            file_path = file_system_util::resolve_relative_path(
                                &file_path, &root, true, true,
                            );
                        }
                        let dir = if is_parent {
                            root.clone()
                        } else {
                            file_system_util::get_parent(&file_path)
                        };
                        window::push_gui(gui_component::make(GuiFileBrowser::new_of(
                            &dir,
                            &file_path,
                            types,
                            &extensions,
                            Some(update_val.clone()),
                            &title,
                        )));
                    });
                    ed
                }
                // MD_MULTILINE_STRING and default
                _ => {
                    // MD_STRING
                    let ed = add_value_with_arrow(&mut row, &lbl, screen_width);

                    let multi_line = iter.r#type == MetaDataType::MdMultilineString;
                    let title = tr(iter.display_prompt);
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
            {
                let metadata = md.metadata.borrow();
                let value = metadata.get(iter.key);
                if matches!(kind, EditorKind::Path) {
                    ed.borrow_mut().set_value(&shown_path(value));
                } else {
                    ed.borrow_mut().set_value(value);
                }
            }
            editors.push(Editor {
                key: iter.key,
                r#type: iter.r#type,
                kind,
                comp: ed,
            });
        }

        let inner = Rc::new(Inner {
            id,
            scraper_params: scraper_params.clone(),
            editors,
            meta_data: md.clone(),
            saved_callback: save_callback,
            delete_func,
            relative_root,
            scraped_p2k: RefCell::new(String::new()),
        });

        let mut buttons = Vec::new();

        if md_type == GameMetadata
            && !scraper_params
                .system
                .has_platform_id(PlatformId::PlatformIgnore)
        {
            let this = inner.clone();
            buttons.push(gui_component::make(ButtonComponent::new(
                tr("SCRAPE"),
                "scrape",
                Some(Rc::new(move || this.fetch())),
            )));
        }

        let save_this = inner.clone();
        buttons.push(gui_component::make(ButtonComponent::new(
            tr("SAVE"),
            "save",
            Some(Rc::new(move || {
                // delete this
                save_this.save(Rc::new(move || window::remove_gui(id)));
            })),
        )));
        buttons.push(gui_component::make(ButtonComponent::new(
            tr("CANCEL"),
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
                    tr("THIS WILL DELETE THE ACTUAL GAME FILE(S)!\nARE YOU SURE?"),
                    tr("YES"),
                    Some(delete_file_and_self.clone()),
                    tr("NO"),
                    None,
                    "",
                    None,
                )));
            };
            buttons.push(gui_component::make(ButtonComponent::new(
                tr("DELETE"),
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
            #[cfg(test)]
            list,
            buttons: button_grid,
            inner,
            menu_shader: MenuFrameShader::from_menu_theme(),
        };

        // resize + center
        if full_screen_menus() {
            // Batocera: full-screen menus (a `batocera` menu theme)
            gui.set_size(
                renderer::get_screen_width() as f32,
                renderer::get_screen_height() as f32,
            );
        } else {
            let width = renderer::get_screen_height()
                .min((renderer::get_screen_width() as f32 * 0.90) as i32)
                as f32;
            gui.set_size(width, renderer::get_screen_height() as f32 * 0.82);
        }
        let size = gui.get_size();
        gui.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
        gui
    }

    /// `mEditors`.
    #[cfg(test)]
    pub fn editors(&self) -> Vec<ComponentRef> {
        self.inner.editors.iter().map(|e| e.comp.clone()).collect()
    }

    /// The metadata key of each editor (`mEditors[i]->getTag()`).
    #[cfg(test)]
    pub fn editor_keys(&self) -> Vec<&'static str> {
        self.inner.editors.iter().map(|e| e.key).collect()
    }

    /// `mList`.
    #[cfg(test)]
    pub fn list(&self) -> &Rc<RefCell<ComponentList>> {
        &self.list
    }

    /// `mButtons`.
    #[cfg(test)]
    pub fn button_grid(&self) -> &Rc<RefCell<ComponentGrid>> {
        &self.buttons
    }

    /// `mSubtitle` text.
    #[cfg(test)]
    pub fn subtitle(&self) -> String {
        self.subtitle.borrow().text().to_owned()
    }

    /// `hasChanges`.
    #[cfg(test)]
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

    /// Batocera's `hitTest`: always hit, as a full-screen GUI, so
    /// that a click outside the editor reaches it.
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &crate::core::math::Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        hits.push_self();
        crate::core::mouse::default_hit_test(self, x, y, parent_trans, hits);
        true
    }

    /// Batocera's `onMouseClick`: a press outside the editor closes
    /// it.
    ///
    /// It closes as BACK does (asking to save the changes, when there are
    /// some); Batocera's `delete this` discarded them.
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        let over = self.background.borrow().base().mouse_over;
        crate::core::mouse::menu_background_click(button, pressed, over, || {
            self.inner.close(false);
        })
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
        if self.base.input_children(config, input) {
            return true;
        }

        let is_start = config.is_mapped_to("start", input);
        if input.value != 0
            && (config.is_mapped_to(crate::core::input_config::button_back(), input) || is_start)
        {
            self.inner.close(is_start);
            return true;
        }

        false
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.grid.borrow_mut().get_help_prompts();
        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "back".to_owned(),
        ));
        prompts.push(("start".to_owned(), "close".to_owned()));
        prompts
    }

    /// `GuiComponent::render`, with Batocera's `menuShader` under the frame
    /// (nothing more without one).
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
            is_manual_scrape: false,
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

    /// The editor of `key`, and its row.
    fn editor(gui: &Rc<RefCell<GuiMetaDataEd>>, key: &str) -> (ComponentRef, usize) {
        let gui = gui.borrow();
        let i = gui.editor_keys().iter().position(|k| *k == key).unwrap();
        (gui.editors()[i].clone(), i)
    }

    /// The selection of the TAGS or GENRES list.
    fn selection(gui: &Rc<RefCell<GuiMetaDataEd>>, key: &str) -> Vec<String> {
        let (ed, _) = editor(gui, key);
        let ed = ed.borrow();
        ed.as_any()
            .downcast_ref::<OptionListComponent<String>>()
            .unwrap()
            .get_selected_objects()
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

    /// Moves from row `from` to the buttons.
    fn to_buttons_from(gui: &Rc<RefCell<GuiMetaDataEd>>, cfg: &InputConfig, from: usize) {
        let rows = gui.borrow().list().borrow().size() as usize;
        for _ in from..rows {
            test_util::press(cfg, DOWN);
        }
        assert_eq!(gui.borrow().grid.borrow().cursor(), Vec2i::new(0, 2));
    }

    /// Moves from the first row to the buttons.
    fn to_buttons(gui: &Rc<RefCell<GuiMetaDataEd>>, cfg: &InputConfig) {
        to_buttons_from(gui, cfg, 0);
    }

    /// Moves from the first row to row `i`.
    fn to_row(cfg: &InputConfig, i: usize) {
        for _ in 0..i {
            test_util::press(cfg, DOWN);
        }
    }

    const GAME_LABELS: [&str; 30] = [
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
        "KIDGAME",
        // Batocera's
        "TAGS",
        "FAN ART",
        "TITLE SHOT",
        "MANUAL",
        "MAGAZINE",
        "MAP",
        "BEZEL (16:9)",
        "BOX BACKSIDE",
        "GAME FAMILY",
        "GENRES",
        "ARCADE SYSTEM",
        "LANGUAGES",
        "REGION",
        "PARENT GAME",
    ];

    /// Batocera's mouse: a click outside the editor's frame closes it
    /// without saving, one on the frame (its title) does not.
    #[test]
    fn a_click_outside_the_editor_closes_it() {
        use crate::core::mouse::test_util as mouse;
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Zelda.nes"]);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let log = Log::default();
        mouse::init();
        let gui = open(&zelda, false, &log);
        let id = gui.borrow().id();
        let gui_ref: ComponentRef = gui.clone();
        let frame: ComponentRef = gui.borrow().background.clone();
        let (x, y) = mouse::point_in(&gui_ref, &frame, 0.5, 0.03);
        mouse::move_to(x, y);
        mouse::click(x, y);
        window::flush_deferred();
        assert_eq!(window::peek_gui_id(), Some(id));
        mouse::move_to(1, 1);
        mouse::click(1, 1);
        window::flush_deferred();
        assert!(window::peek_gui_id() != Some(id));
        assert!(log.borrow().is_empty(), "{:?}", log.borrow());

        // with a change, it asks to save, as BACK does
        let gui = open(&zelda, false, &log);
        let (name, _) = editor(&gui, "name");
        name.borrow_mut().set_value("Zelda II");
        mouse::move_to(1, 1);
        mouse::click(1, 1);
        window::flush_deferred();
        assert!(crate::app::guis::gui_settings::test_util::top_is::<
            crate::core::guis::gui_msg_box::GuiMsgBox,
        >());
        crate::app::guis::test_util::clear_stack();
        mouse::deinit();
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
        assert_eq!(labels(&gui), GAME_LABELS);
        let v = values(&gui);
        assert_eq!(v[0], "Zelda");
        assert_eq!(v[7], "0.7");
        assert_eq!(
            v[9..16],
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
        // nothing changed by opening it
        assert!(!gui.borrow().has_changes());
        test_util::clear_stack();

        // a folder: its own fields and Batocera's folder fields, no
        // scraping, no delete
        let rpg = test_util::child(root, "rpg");
        let gui = open(&rpg, false, &log);
        assert_eq!(gui.borrow().subtitle(), "FOLDER: RPG");
        let l = labels(&gui);
        assert_eq!(l.len(), 21);
        assert!(!l.iter().any(|l| l.starts_with("RELEASE")));
        assert_eq!(
            l[12..],
            [
                "HIDDEN",
                "TAGS",
                "FAN ART",
                "TITLE SHOT",
                "MANUAL",
                "MAGAZINE",
                "MAP",
                "BEZEL (16:9)",
                "BOX BACKSIDE"
            ]
        );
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

        // the name: a text popup (the on-screen keyboard: A edits the text
        // field, RETURN stops, START accepts)
        test_util::press(&cfg, A);
        assert_eq!(popup_multi_line(), ("Zelda".to_owned(), false));
        test_util::press(&cfg, A);
        window::text_input(" II");
        test_util::press(&cfg, A);
        test_util::press(&cfg, START);
        assert_eq!(values(&gui)[0], "Zelda II");
        // nothing saved yet
        assert_eq!(zelda.metadata.borrow().get("name"), "Zelda");

        // the description is multi-line
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert_eq!(popup_multi_line(), (String::new(), true));
        test_util::press(&cfg, B);

        // the image: a file browser
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        assert!(
            window::peek_gui()
                .unwrap()
                .borrow()
                .as_any()
                .is::<GuiFileBrowser>()
        );
        test_util::press(&cfg, B);
        window::flush_deferred();

        // favorite: a switch
        for _ in 3..13 {
            test_util::press(&cfg, DOWN);
        }
        test_util::press(&cfg, A);
        assert_eq!(values(&gui)[13], "true");

        // SAVE
        to_buttons_from(&gui, &cfg, 13);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        assert_eq!(*log.borrow(), ["saved"]);
        assert_eq!(test_util::ext::take_log(), ["refresh collections Zelda II"]);
        assert_eq!(zelda.metadata.borrow().get("name"), "Zelda II");
        assert_eq!(zelda.metadata.borrow().get("favorite"), "true");
        // re-indexed
        {
            let mut idx = system.get_index().borrow_mut();
            let favorites = idx
                .counted()
                .all_index_keys(FilterIndexType::FavoritesFilter);
            assert_eq!(favorites.get("TRUE"), Some(&1));
            assert_eq!(favorites.get("FALSE"), None);
        }
        // SaveGamelistsMode "always"
        let gamelist = std::fs::read_to_string(format!("{}/nes/gamelist.xml", fx.roms)).unwrap();
        assert!(gamelist.contains("<name>Zelda II</name>"));
        // ES bug fixed: the unset release date is not written as 1970
        assert!(!gamelist.contains("releasedate"));
        assert_eq!(
            zelda.metadata.borrow().get("releasedate"),
            "not-a-date-time"
        );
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

        // ES bug fixed: an unset release date is no change
        zelda
            .metadata
            .borrow_mut()
            .set("releasedate", "not-a-date-time");
        let gui = open(&zelda, false, &log);
        assert!(!gui.borrow().has_changes());
        test_util::press(&cfg, B);
        assert_eq!(window::get_gui_stack_size(), 1);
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
        assert_eq!(
            zelda.metadata.borrow().get("releasedate"),
            "19860221T000000"
        );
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
    fn tags_and_genres() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Zelda.nes"]);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        zelda.metadata.borrow_mut().set("genre", "Action");
        zelda.metadata.borrow_mut().set("tags", "LIKED");
        zelda.metadata.borrow_mut().reset_changed_flag();
        let log = Log::default();
        let cfg = test_util::keyboard();

        // the genre ids, computed in memory when the editor opens
        let gui = open(&zelda, false, &log);
        assert_eq!(zelda.metadata.borrow().get("genres"), "10");
        assert!(!zelda.metadata.borrow().was_changed());
        assert_eq!(selection(&gui, "genres"), ["10"]);
        assert_eq!(selection(&gui, "tags"), ["LIKED"]);
        let (tags, tags_row) = editor(&gui, "tags");
        {
            let tags = tags.borrow();
            let tags = tags
                .as_any()
                .downcast_ref::<OptionListComponent<String>>()
                .unwrap();
            assert_eq!(
                tags.names().next().unwrap(),
                file_tag::editor_label(&file_tag::values()[0])
            );
        }
        assert!(!gui.borrow().has_changes());

        // TAGS: FINISHED added in the popup
        to_row(&cfg, tags_row);
        test_util::press(&cfg, A);
        test_util::press(&cfg, A);
        test_util::press(&cfg, B);
        window::flush_deferred();
        assert_eq!(selection(&gui, "tags"), ["FINISHED", "LIKED"]);
        assert!(gui.borrow().has_changes());

        // GENRES: Adventure instead of Action
        let (genres_ed, genres_row) = editor(&gui, "genres");
        genres_ed
            .borrow_mut()
            .as_any_mut()
            .downcast_mut::<OptionListComponent<String>>()
            .unwrap()
            .select_none();
        to_row(&cfg, genres_row - tags_row);
        test_util::press(&cfg, A);
        test_util::press(&cfg, DOWN);
        test_util::press(&cfg, A);
        test_util::press(&cfg, B);
        window::flush_deferred();
        assert_eq!(selection(&gui, "genres"), ["3566"]);

        // SAVE: the genre text follows the ids
        to_buttons_from(&gui, &cfg, genres_row);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert_eq!(window::get_gui_stack_size(), 1);
        let md = zelda.metadata.borrow();
        assert_eq!(md.get("tags"), "FINISHED,LIKED");
        assert_eq!(md.get("genres"), "3566");
        assert_eq!(
            md.get("genre"),
            genres::genre_string_from_ids(&["3566"], false)
        );
    }

    #[test]
    fn media_paths() {
        let fx = Fixture::new();
        let system = fx.system("nes", &[], &["Zelda.nes", "images/zelda.png"]);
        let zelda = test_util::child(system.get_root_folder(), "Zelda");
        let start = system.get_start_path().to_owned();
        zelda
            .metadata
            .borrow_mut()
            .set("image", format!("{start}/images/zelda.png"));
        let log = Log::default();
        let cfg = test_util::keyboard();

        // shown relative to the system's folder, stored absolute
        let gui = open(&zelda, false, &log);
        let (image, _) = editor(&gui, "image");
        assert_eq!(image.borrow().get_value(), "./images/zelda.png");
        assert!(!gui.borrow().has_changes());

        // a file outside the folder: a copy next to the game's media
        let outside = format!("{}/../box.png", fx.roms);
        std::fs::write(&outside, "png").unwrap();
        let (fanart, _) = editor(&gui, "fanart");
        fanart.borrow_mut().set_value(&outside);
        assert!(gui.borrow().has_changes());
        to_buttons(&gui, &cfg);
        test_util::press(&cfg, RIGHT);
        test_util::press(&cfg, A);
        assert!(top_msg().unwrap().starts_with("SOME FILES YOU LINKED"));
        test_util::press(&cfg, A); // YES
        assert_eq!(window::get_gui_stack_size(), 1);
        let copy = format!("{start}/images/Zelda-fanart.png");
        assert_eq!(zelda.metadata.borrow().get("fanart"), copy);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "png");
        assert_eq!(
            zelda.metadata.borrow().get("image"),
            format!("{start}/images/zelda.png")
        );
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
        // ScreenScraper only (no TheGamesDB request), ES's single picture
        crate::core::settings::set_string(
            "DisabledManualScrapers",
            "TheGamesDB;HfsDB;IGDB;ArcadeDB;MiSTer Artwork;Libretro",
        );
        crate::core::settings::set_string("ScrapperImageSrc", "box-2D");
        crate::core::settings::set_string("ScrapperThumbSrc", "");
        crate::core::settings::set_string("ScrapperLogoSrc", "");
        let system = fx.system("megadrive", &[PlatformId::SegaMegaDrive], &["Sonic.zip"]);
        let sonic = test_util::child(system.get_root_folder(), "Sonic");
        sonic.metadata.borrow_mut().set("favorite", "true");
        sonic.metadata.borrow_mut().set("marquee", "/m.png");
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
        // Batocera: the media are saved next to the ROMs
        assert_eq!(v[3], "./images/Sonic-image.png");
        // Batocera: media the result has none of are kept, and the flags
        assert_eq!(v[5], "/m.png");
        assert_eq!(v[9], "Sonic Team");
        assert_eq!(v[12], "2");
        assert_eq!(v[13], "true");
        // not saved until SAVE
        assert_eq!(sonic.metadata.borrow().get("name"), "Sonic");
        assert!(gui.borrow().has_changes());
        test_api_url::set(None);
    }
}
