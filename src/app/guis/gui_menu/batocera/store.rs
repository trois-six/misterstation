//! CONTENT DOWNLOADER of a Batocera installation: Batocera's
//! `GuiBatoceraStore`, re-implemented from its behavior. `batocera-store
//! list` gives the packages of Batocera's pacman repositories; the screen
//! shows them in a tab per repository, grouped (a system's packages under
//! its name), each row an icon, the description, the name, version,
//! packager, repository and size, and a preview when the list has some.
//! A row's popup installs, updates or removes the package through the
//! background queue ([`content_installer::enqueue_script`]: `batocera-store
//! install|remove`). SEARCH (or Y) filters on the name, REFRESH asks the
//! repositories again (`batocera-store refresh` and `clean-all`), UPDATE
//! INSTALLED CONTENT updates the installed packages (`batocera-store
//! update`).
//!
//! Built on ES's menu ([`GuiSettings`] with tabs) in Batocera's window:
//! `min(1.125 x the screen height, 95 % of its width)` wide, 87.5 % of
//! the screen high, centered; the whole screen with full-screen menus.
//!
//! Lean differences with Batocera, which asks `batocera-store list` again
//! on the UI thread after each queued item (nothing changed yet) and after
//! each one installed: the rows are rebuilt from the list in memory when
//! an item is queued, and the list is asked again on the background
//! worker when one is installed; `uname -m` runs with the first list, on
//! the worker, instead of in the constructor.
//!
//! Cost: nothing until opened. Opening: one `batocera-store list` (a
//! pacman query) and one `uname -m` behind "PLEASE WAIT", one row per
//! package of the tab; the previews of the rows on screen are downloaded
//! when first drawn (kept 10 minutes), the list's rows being updated every
//! frame while it is open, as in Batocera.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::super::super::gui_loading::{GuiLoading, run_in_background};
use super::super::super::gui_settings::{self, GuiSettings};
use super::super::super::gui_theme_installer::PreviewBox;
use crate::app::api_system::{self, PacmanPackage};
use crate::app::content_installer::{self, ContentInstalledListener, ContentType};
use crate::app::system_data;
use crate::core::components::component_list::{ComponentListRow, UpdateType};
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::{
    apply_color_opacity, menu_theme, screen_full_screen_menus,
};
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig, button_back};
use crate::core::locale::{self, tr};
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::utils::string_util;
use crate::core::window;

/// The download icon (``).
pub(super) const ICON_DOWNLOAD: &str = "\u{F019}";
/// The installed icon (``).
pub(super) const ICON_INSTALLED: &str = "\u{F058}";
/// A queued item's icon (``).
pub(super) const ICON_PENDING: &str = "\u{F04B}";
/// The removal icon (``).
pub(super) const ICON_REMOVE: &str = "\u{F014}";

/// The window's size (`centerWindow`).
fn window_size() -> Vec2 {
    let (sw, sh) = (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    );
    if screen_full_screen_menus() {
        Vec2::new(sw, sh)
    } else {
        Vec2::new((sh * 1.125).min(sw * 0.95), sh * 0.875)
    }
}

/// `Utils::FileSystem::kiloBytesToString`: `12.34 MB`.
///
/// Batocera bug fixed: a size of 1024 TB or more read past the unit list;
/// it stays in TB.
pub(super) fn kilo_bytes_to_string(mut size: u64) -> String {
    const SIZES: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut div = 0;
    let mut rem = 0;
    while size >= 1024 && div < SIZES.len() - 1 {
        rem = size % 1024;
        div += 1;
        size /= 1024;
    }
    format!("{:.2} {}", size as f64 + rem as f64 / 1024.0, SIZES[div])
}

/// `queryPackages`: the packages, their groups readable (a system's
/// packages, `sys-<system>`, under its full name in capitals and left out
/// for a system unknown here; MISC without a group), sorted by group then
/// description.
pub(super) fn query_packages() -> Vec<PacmanPackage> {
    let system_names = system_data::get_known_system_names();
    let packages = api_system::get_batocera_store_packages();
    arrange_packages(packages, &system_names)
}

/// [`query_packages`] on `packages`.
pub(super) fn arrange_packages(
    packages: Vec<PacmanPackage>,
    system_names: &std::collections::BTreeMap<String, String>,
) -> Vec<PacmanPackage> {
    let mut copy = Vec::new();
    for mut package in packages {
        if package.group.is_empty() {
            package.group = tr("MISC").to_owned();
        } else if let Some(sys_name) = package.group.strip_prefix("sys-") {
            let Some(full_name) = system_names.get(sys_name) else {
                continue;
            };
            package.group = string_util::to_upper(full_name);
        } else {
            package.group = tr(&string_util::to_upper(&package.group)).to_owned();
        }
        copy.push(package);
    }
    copy.sort_by(|a, b| {
        if a.group == b.group {
            a.description
                .to_lowercase()
                .cmp(&b.description.to_lowercase())
        } else {
            a.group.cmp(&b.group)
        }
    });
    copy
}

/// The open downloader.
struct Store {
    menu: Weak<RefCell<MenuComponent>>,
    packages: RefCell<Vec<PacmanPackage>>,
    /// `mArchitecture` (`uname -m`).
    architecture: RefCell<String>,
    /// `mTabFilter`: the repository shown.
    tab_filter: RefCell<String>,
    /// `mTextFilter`: SEARCH's text.
    text_filter: RefCell<String>,
    /// The tabs were made from the first list.
    tabs_made: Cell<bool>,
    /// Kept alive with the screen (`UnregisterNotify` when dropped).
    listener: RefCell<Option<Rc<ContentInstalledListener>>>,
}

impl Store {
    /// Whether `package` is for this machine.
    fn is_for_this_arch(&self, package: &PacmanPackage) -> bool {
        let arch = self.architecture.borrow();
        arch.is_empty() || package.arch.is_empty() || package.arch == "any" || package.arch == *arch
    }

    /// `loadList(updatePackageList, restoreIndex)`.
    fn load_list(self: &Rc<Self>, restore_index: bool) {
        let Some(menu_rc) = self.menu.upgrade() else {
            return;
        };
        let Ok(mut menu) = menu_rc.try_borrow_mut() else {
            // called while the menu handles an event: right after it
            let this = Rc::downgrade(self);
            window::defer(move || {
                if let Some(this) = this.upgrade() {
                    this.load_list(restore_index);
                }
            });
            return;
        };

        // the tabs: the repositories of the first list
        if !self.tabs_made.get() {
            let mut repositories: Vec<String> = Vec::new();
            for package in self.packages.borrow().iter() {
                if self.is_for_this_arch(package) && !repositories.contains(&package.repository) {
                    repositories.push(package.repository.clone());
                }
            }
            if !repositories.is_empty() {
                repositories.sort();
                drop(menu);
                {
                    let mut m = menu_rc.borrow_mut();
                    for (i, repository) in repositories.iter().enumerate() {
                        m.add_tab(repository, &i.to_string(), i == 0);
                    }
                }
                *self.tab_filter.borrow_mut() = repositories[0].clone();
                self.tabs_made.set(true);
                let this = Rc::downgrade(self);
                menu_rc
                    .borrow_mut()
                    .set_on_tab_index_changed(Some(Rc::new(move || {
                        if let Some(this) = this.upgrade() {
                            this.on_tab_changed();
                        }
                    })));
                menu = menu_rc.borrow_mut();
            }
        }

        let idx = if restore_index {
            menu.get_cursor_index()
        } else {
            -1
        };
        menu.clear();

        let width = menu.get_size().x;
        let packages = self.packages.borrow();
        let has_images = packages.iter().any(|p| !p.preview_url.is_empty());
        let tab_filter = self.tab_filter.borrow();
        let text_filter = self.text_filter.borrow().to_lowercase();

        let mut last_group: Option<&str> = None;
        let mut i = 0;
        for package in packages.iter() {
            if !self.is_for_this_arch(package) {
                continue;
            }
            if !tab_filter.is_empty() && package.repository != *tab_filter {
                continue;
            }
            if !text_filter.is_empty() && !package.name.to_lowercase().contains(&text_filter) {
                continue;
            }

            if last_group != Some(package.group.as_str()) {
                menu.add_group(&package.group, false, false);
            }
            last_group = Some(&package.group);

            let entry = StoreEntry::new(package, has_images, width);
            let pending = entry.is_install_pending();
            let height = entry.get_size().y;

            let mut row = ComponentListRow::new();
            row.add_element(gui_component::make(entry), true, true);
            if has_images && !package.preview_url.is_empty() {
                row.add_element(
                    gui_component::make(PreviewBox::new(&package.preview_url, width, height)),
                    false,
                    false,
                );
            }
            if !pending {
                let this = Rc::downgrade(self);
                let package = package.clone();
                row.make_accept_input_handler(move || process_package(&this, &package));
            }
            menu.add_row_ex(&row, i == idx, false, "");
            i += 1;
        }

        if i == 0 {
            let theme = menu_theme();
            let mut row = ComponentListRow::new();
            row.selectable = false;
            let text = TextComponent::with_text(
                tr("No items"),
                theme.text_small_font(),
                theme.text_color,
                Alignment::Center,
            );
            row.add_element(gui_component::make(text), true, true);
            menu.add_row_ex(&row, false, false, "");
        }

        menu.update_size();
    }

    /// A tab chosen: its repository's packages (`mReloadList = 3`).
    fn on_tab_changed(self: &Rc<Self>) {
        let Some(menu) = self.menu.upgrade() else {
            return;
        };
        let Some(tab) = menu.try_borrow().ok().map(|m| m.get_tab_index()) else {
            return;
        };
        let repository = {
            let mut repositories: Vec<String> = self
                .packages
                .borrow()
                .iter()
                .filter(|p| self.is_for_this_arch(p))
                .map(|p| p.repository.clone())
                .collect();
            repositories.sort();
            repositories.dedup();
            repositories.get(tab.max(0) as usize).cloned()
        };
        if let Some(repository) = repository
            && *self.tab_filter.borrow() != repository
        {
            *self.tab_filter.borrow_mut() = repository;
            self.load_list(false);
        }
    }

    /// `OnContentInstalled`: a package installed or removed, the list
    /// asked again (on the worker) and the rows rebuilt.
    fn on_content_installed(self: &Rc<Self>, kind: ContentType) {
        if !matches!(
            kind,
            ContentType::StoreInstall | ContentType::StoreUninstall
        ) {
            return;
        }
        let ui = window::ui_thread();
        run_in_background(move || {
            let packages = query_packages();
            // the screen's state stays on the UI thread
            ui.post(move || {
                if let Some(store) = OPEN.with(|o| o.borrow().upgrade()) {
                    *store.packages.borrow_mut() = packages;
                    store.load_list(true);
                }
            });
        });
    }
}

thread_local! {
    /// The open downloader, on the UI thread (the list asked again on the
    /// worker comes back to it).
    static OPEN: RefCell<Weak<Store>> = const { RefCell::new(Weak::new()) };
}

/// `GuiBatoceraStore(window)`.
pub(super) fn open() {
    let mut s = GuiSettings::new_tabbed(tr("CONTENT DOWNLOADER"));
    s.set_subtitle(tr("SELECT CONTENT TO INSTALL/REMOVE"));
    // the previews of every row download and appear (UPDATE_ALWAYS)
    s.set_update_type(UpdateType::Always);

    let store = Rc::new(Store {
        menu: Rc::downgrade(s.menu()),
        packages: RefCell::new(Vec::new()),
        architecture: RefCell::new(String::new()),
        tab_filter: RefCell::new(String::new()),
        text_filter: RefCell::new(String::new()),
        tabs_made: Cell::new(false),
        listener: RefCell::new(None),
    });

    let id = s.id();
    {
        let mut menu = s.menu().borrow_mut();
        menu.clear_buttons();
        let w = Rc::downgrade(&store);
        menu.add_button(tr("SEARCH"), tr("SEARCH"), move || show_search(&w));
        let w = Rc::downgrade(&store);
        menu.add_button(tr("REFRESH"), tr("REFRESH"), move || {
            load_packages_async(&w, true, true);
        });
        let w = Rc::downgrade(&store);
        menu.add_button(
            tr("UPDATE INSTALLED CONTENT"),
            tr("UPDATE INSTALLED CONTENT"),
            move || load_packages_async(&w, true, false),
        );
        menu.add_button(tr("BACK"), tr("BACK"), move || gui_settings::delete_gui(id));

        // centerWindow
        menu.set_fixed_size(Some(window_size()));
        let size = menu.get_size();
        menu.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
    }

    let weak = Rc::downgrade(&store);
    let listener: Rc<ContentInstalledListener> = Rc::new(move |kind, _name, _success| {
        if let Some(store) = weak.upgrade() {
            store.on_content_installed(kind);
        }
    });
    content_installer::register_notify(&listener);
    *store.listener.borrow_mut() = Some(listener);
    OPEN.with(|o| *o.borrow_mut() = Rc::downgrade(&store));

    window::push_gui(gui_component::make(GuiBatoceraStore {
        settings: s,
        store: store.clone(),
    }));

    // mReloadList = 1: loadPackagesAsync(false, true)
    load_packages_async(&Rc::downgrade(&store), false, true);
}

/// `loadPackagesAsync(updatePackageList, refreshOnly)`: behind "PLEASE
/// WAIT", the repositories refreshed or the installed packages updated if
/// asked, then the list.
fn load_packages_async(store: &Weak<Store>, update_package_list: bool, refresh_only: bool) {
    let first = store
        .upgrade()
        .is_some_and(|s| s.architecture.borrow().is_empty());
    let weak = store.clone();
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| {
            if update_package_list {
                if refresh_only {
                    api_system::refresh_batocera_store_package_list();
                } else {
                    api_system::update_batocera_store_package_list();
                }
            }
            let architecture = first.then(api_system::get_running_architecture);
            (query_packages(), architecture)
        },
        Some(Box::new(
            move |(packages, architecture): (Vec<PacmanPackage>, Option<String>)| {
                let Some(store) = weak.upgrade() else {
                    return;
                };
                if let Some(architecture) = architecture {
                    *store.architecture.borrow_mut() = architecture;
                }
                *store.packages.borrow_mut() = packages;
                store.load_list(!update_package_list);
            },
        )),
    )));
}

/// `showSearch`: the name filter's text editor.
fn show_search(store: &Weak<Store>) {
    let Some(s) = store.upgrade() else {
        return;
    };
    let current = s.text_filter.borrow().clone();
    let weak = store.clone();
    window::push_gui(gui_component::make(GuiTextEditPopup::new(
        tr("SEARCH"),
        &current,
        Rc::new(move |value: &str| {
            if let Some(store) = weak.upgrade() {
                *store.text_filter.borrow_mut() = value.to_owned();
                store.load_list(false);
            }
        }),
        false,
    )));
}

/// `processPackage`: UPDATE and REMOVE, or INSTALL.
fn process_package(store: &Weak<Store>, package: &PacmanPackage) {
    if package.name.is_empty() {
        return;
    }

    let mut msg_box = GuiSettings::new(&package.name);
    msg_box.set_subtitle(&package.description);
    let id = msg_box.id();

    let queue = |kind: ContentType| {
        let store = store.clone();
        let name = package.name.clone();
        Rc::new(move || {
            if kind == ContentType::StoreInstall {
                window::display_notification_message(
                    &format!(
                        "{ICON_DOWNLOAD} {}",
                        locale::fmt(tr("'{}' ADDED TO DOWNLOAD QUEUE"), &[&name])
                    ),
                    -1,
                );
            } else {
                window::display_notification_message(
                    &format!("{ICON_REMOVE} {}", tr("UNINSTALLATION ADDED TO QUEUE")),
                    -1,
                );
            }
            content_installer::enqueue_script(kind, &name);
            // mReloadList = 2: the row shows the queue
            if let Some(store) = store.upgrade() {
                store.load_list(true);
            }
            gui_settings::delete_gui(id);
        }) as Rc<dyn Fn()>
    };

    if package.is_installed() {
        msg_box.add_entry(
            &format!("{ICON_DOWNLOAD} {}", tr("UPDATE")),
            false,
            Some(queue(ContentType::StoreInstall)),
            false,
            false,
        );
        msg_box.add_entry(
            &format!("{ICON_REMOVE} {}", tr("REMOVE")),
            false,
            Some(queue(ContentType::StoreUninstall)),
            false,
            false,
        );
    } else {
        msg_box.add_entry(
            &format!("{ICON_DOWNLOAD} {}", tr("INSTALL")),
            false,
            Some(queue(ContentType::StoreInstall)),
            false,
            false,
        );
    }

    window::push_gui(gui_component::make(msg_box));
}

/// `class GuiBatoceraStore`: the menu with Y for SEARCH.
pub(super) struct GuiBatoceraStore {
    settings: GuiSettings,
    store: Rc<Store>,
}

impl GuiBatoceraStore {
    /// The menu (tests).
    #[cfg(test)]
    pub(super) fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        self.settings.menu()
    }
}

impl GuiComponent for GuiBatoceraStore {
    fn base(&self) -> &GuiComponentBase {
        GuiComponent::base(&self.settings)
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        GuiComponent::base_mut(&mut self.settings)
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if config.is_mapped_to(crate::core::input_config::button_y(), input) && input.value != 0 {
            show_search(&Rc::downgrade(&self.store));
            return true;
        }
        self.settings.input(config, input)
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.settings.get_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.settings.menu().borrow_mut().get_help_prompts();
        prompts.push((button_back().to_owned(), tr("BACK").to_owned()));
        prompts.push(("y".to_owned(), tr("SEARCH").to_owned()));
        prompts
    }
}

// ---------------------------------------------------------------------------
// GuiBatoceraStoreEntry
// ---------------------------------------------------------------------------

/// The details line of a package: name, version, packager, repository
/// (but Batocera's), size; the queue's text for a queued package.
pub(super) fn details_text(entry: &PacmanPackage, with_preview: bool, pending: bool) -> String {
    if pending {
        return tr("CURRENTLY IN DOWNLOAD QUEUE").to_owned();
    }
    let mut details = if with_preview {
        format!(
            "\u{f0C5}  {}  \u{f085}  {}\r\n  \u{f007}  {}",
            entry.name, entry.available_version, entry.packager
        )
    } else {
        format!(
            "\u{f0C5}  {}  \u{f085}  {}  \u{f007}  {}",
            entry.name, entry.available_version, entry.packager
        )
    };
    if !entry.repository.is_empty() && entry.repository != "batocera" {
        details += &format!("  \u{f114}  {}", entry.repository);
    }
    if entry.installed_size > 0 {
        details += &format!(
            "  \u{f0A0}  {}",
            kilo_bytes_to_string(entry.installed_size as u64)
        );
    } else if entry.download_size > 0 {
        details += &format!(
            "  \u{f0A0}  {}",
            kilo_bytes_to_string(entry.download_size as u64)
        );
    }
    details
}

/// One package row (`GuiBatoceraStoreEntry` without its preview, which is
/// the row's second element): the icon column, the description over the
/// details.
pub(super) struct StoreEntry {
    base: GuiComponentBase,
    image: TextComponent,
    text: TextComponent,
    substring: TextComponent,
    is_pending: bool,
    /// The gap between the icon column and the texts (1.5 % of the menu).
    gap: f32,
    /// The icon column (50 pixels of Batocera's window).
    icon_column: f32,
}

impl StoreEntry {
    pub(super) fn new(entry: &PacmanPackage, with_preview: bool, menu_width: f32) -> Self {
        let theme = menu_theme();
        let installed = entry.is_installed();
        let is_pending = content_installer::is_in_queue(ContentType::StoreInstall, &entry.name)
            || content_installer::is_in_queue(ContentType::StoreUninstall, &entry.name);

        let (icon, icon_opacity, text_opacity, details_opacity) = if is_pending {
            (ICON_PENDING, 120, 150, 120)
        } else if installed {
            (ICON_INSTALLED, 255, 255, 192)
        } else {
            (ICON_DOWNLOAD, 192, 255, 192)
        };

        let mut image = TextComponent::with_text(
            icon,
            theme.text_font(),
            apply_color_opacity(theme.text_color, icon_opacity),
            Alignment::Center,
        );
        image.set_vertical_alignment(Alignment::Top);

        let mut text = TextComponent::with_text(
            &entry.description,
            theme.text_font(),
            apply_color_opacity(theme.text_color, text_opacity),
            Alignment::start(),
        );
        text.set_line_spacing(1.5);
        text.set_vertical_alignment(Alignment::Top);

        let mut substring = TextComponent::with_text(
            &details_text(entry, with_preview, is_pending),
            theme.text_small_font(),
            apply_color_opacity(theme.text_color, details_opacity),
            Alignment::start(),
        );
        substring.set_vertical_alignment(Alignment::Top);

        let window_width = window_size().x;
        let mut e = Self {
            base: GuiComponentBase::new(),
            image,
            text,
            substring,
            is_pending,
            gap: 0.015 * menu_width,
            icon_column: if window_width > 0.0 {
                50.0 / window_width * menu_width
            } else {
                50.0
            },
        };
        let height = if with_preview {
            (theme.text_font().get_height(DEFAULT_LINE_SPACING)
                + theme.text_small_font().get_height(DEFAULT_LINE_SPACING) * 2.0)
                * 1.15
        } else {
            (theme.text_font().get_height(1.5) * 1.1
                + theme
                    .text_small_font()
                    .size_text(e.substring.text(), DEFAULT_LINE_SPACING)
                    .y)
                * 1.15
        };
        e.set_size(0.0, height);
        e
    }

    /// `isInstallPending`.
    pub(super) fn is_install_pending(&self) -> bool {
        self.is_pending
    }

    /// The grid's layout: icon column, a 1.5 % gap, the texts centered
    /// vertically.
    fn layout(&mut self) {
        let size = self.base.size();
        let theme = menu_theme();
        let name_height = theme.text_font().get_height(1.5);
        let details_height = theme
            .text_small_font()
            .size_text(self.substring.text(), DEFAULT_LINE_SPACING)
            .y;
        let top = ((size.y - name_height - details_height) / 2.0).max(0.0);
        let x = self.icon_column + self.gap;
        let w = (size.x - x).max(0.0);
        self.image.set_position(0.0, top, 0.0);
        self.image.set_size(self.icon_column, name_height);
        self.text.set_position(x, top, 0.0);
        self.text.set_size(w, name_height);
        self.substring.set_position(x, top + name_height, 0.0);
        self.substring.set_size(w, details_height);
    }
}

impl GuiComponent for StoreEntry {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.layout();
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.image.render(&trans);
        self.text.render(&trans);
        self.substring.render(&trans);
    }

    fn get_value(&self) -> String {
        self.text.text().to_owned()
    }
}
