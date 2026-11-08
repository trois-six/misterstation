//! THE BEZEL PROJECT of a Batocera installation: Batocera's
//! `GuiBezelInstaller`, re-implemented from its behavior.
//! `batocera-es-thebezelproject list` gives the systems the bezel project
//! has bezels for; the screen lists those of the installed systems (an
//! icon, the system's name, the project's URL). A row's popup installs,
//! updates or removes the system's bezels through the background queue
//! ([`content_installer::enqueue_script`]: `batocera-es-thebezelproject
//! install|remove <system>`). Once a system's bezels are installed, it uses
//! them (`<system>.bezel=thebezelproject`) unless it or the global setting
//! chose a set; once removed, a system using them goes back to AUTO.
//!
//! Batocera bug fixed: Batocera removed the bezels on the UI thread
//! without telling the queue's listeners, so the system kept
//! `<system>.bezel=thebezelproject` (bezels that were gone), against its
//! own "When uninstalled, set auto" rule; the removal goes through the
//! queue like an install, and the rule applies.
//!
//! Built on ES's menu ([`GuiSettings`]) in Batocera's window: `min(1.125 x
//! the screen height, 90 % of its width)` wide, 87.5 % of the screen high,
//! centered; the whole screen with full-screen menus.
//!
//! Cost: nothing until opened. Opening: one `batocera-es-thebezelproject
//! list` behind "PLEASE WAIT" (a download of the project's list), one row
//! per installed system it names.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::super::super::gui_loading::GuiLoading;
use super::super::super::gui_settings::{self, GuiSettings};
use super::super::super::gui_theme_installer::window_size;
use super::store::{ICON_DOWNLOAD, ICON_INSTALLED, ICON_PENDING, ICON_REMOVE};
use crate::app::api_system::{self, BatoceraBezel};
use crate::app::content_installer::{self, ContentInstalledListener, ContentType};
use crate::app::system_data;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::{apply_color_opacity, menu_theme};
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::locale::{self, tr};
use crate::core::math::Transform;
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::system_conf;
use crate::core::window;

/// The open installer.
struct Installer {
    menu: Weak<RefCell<MenuComponent>>,
    bezels: RefCell<Vec<BatoceraBezel>>,
    /// Kept alive with the screen (`UnregisterNotify` when dropped).
    listener: RefCell<Option<Rc<ContentInstalledListener>>>,
}

impl Installer {
    /// `loadList`: the bezels of the installed systems.
    fn load_list(self: &Rc<Self>) {
        let Some(menu) = self.menu.upgrade() else {
            return;
        };
        let Ok(mut menu) = menu.try_borrow_mut() else {
            // called while the menu handles an event: right after it
            let this = Rc::downgrade(self);
            window::defer(move || {
                if let Some(this) = this.upgrade() {
                    this.load_list();
                }
            });
            return;
        };

        let idx = menu.get_cursor_index();
        menu.clear();
        let width = menu.get_size().x;
        let systems = system_data::system_vector();

        let mut i = 0;
        for bezel in self.bezels.borrow().iter() {
            let Some(system) = systems.iter().find(|s| s.get_name() == bezel.name) else {
                continue;
            };
            let entry = BezelEntry::new(bezel, system.get_full_name(), width);
            let pending = entry.is_install_pending();
            let mut row = ComponentListRow::new();
            row.add_element(gui_component::make(entry), true, true);
            if !pending {
                let this = Rc::downgrade(self);
                let bezel = bezel.clone();
                row.make_accept_input_handler(move || process_bezel(&this, &bezel));
            }
            menu.add_row_ex(&row, i == idx, false, "");
            i += 1;
        }
        menu.update_size();
    }

    /// `OnContentInstalled`.
    fn on_content_installed(self: &Rc<Self>, kind: ContentType, name: &str, success: bool) {
        on_bezels_installed(kind, name, success);
        if matches!(
            kind,
            ContentType::BezelInstall | ContentType::BezelUninstall
        ) {
            // mReloadList = 2: the list in memory, the installed states
            // from the queue's result
            if success {
                for bezel in self.bezels.borrow_mut().iter_mut() {
                    if bezel.name == name {
                        bezel.is_installed = kind == ContentType::BezelInstall;
                    }
                }
            }
            self.load_list();
        }
    }
}

/// The decoration of a system whose bezels were just installed or
/// removed: installed, the system uses them unless it chose a set or the
/// global setting is AUTO; removed, a system using them goes back to AUTO.
pub(super) fn on_bezels_installed(kind: ContentType, name: &str, success: bool) {
    if !success {
        return;
    }
    let key = format!("{name}.bezel");
    match kind {
        ContentType::BezelInstall => {
            let global = system_conf::get("global.bezel");
            // When installed, set thebezelproject as default decorations
            // for the system, if the global setting is not set to "AUTO"
            let current = system_conf::get(&key);
            if (current.is_empty() || current == "AUTO") && !global.is_empty() && global != "AUTO" {
                system_conf::set(&key, "thebezelproject");
            }
        }
        // When uninstalled, set "auto" as default decorations for the
        // system, if it was thebezelproject before
        ContentType::BezelUninstall if system_conf::get(&key) == "thebezelproject" => {
            system_conf::set(&key, "");
        }
        _ => {}
    }
}

/// `GuiBezelInstaller(window)`.
pub(super) fn open() {
    let mut s = GuiSettings::new(tr("THE BEZEL PROJECT"));
    s.set_subtitle(tr("SELECT BEZELS TO INSTALL/REMOVE"));
    {
        let mut menu = s.menu().borrow_mut();
        // centerWindow
        menu.set_fixed_size(Some(window_size()));
        let size = menu.get_size();
        menu.set_position(
            (renderer::get_screen_width() as f32 - size.x) / 2.0,
            (renderer::get_screen_height() as f32 - size.y) / 2.0,
            0.0,
        );
    }

    let installer = Rc::new(Installer {
        menu: Rc::downgrade(s.menu()),
        bezels: RefCell::new(Vec::new()),
        listener: RefCell::new(None),
    });
    let weak = Rc::downgrade(&installer);
    let listener: Rc<ContentInstalledListener> = Rc::new(move |kind, name, success| {
        if let Some(installer) = weak.upgrade() {
            installer.on_content_installed(kind, name, success);
        }
    });
    content_installer::register_notify(&listener);
    *installer.listener.borrow_mut() = Some(listener);

    // the menu owns the installer through its save function
    let keep = installer.clone();
    s.add_save_func(move || {
        let _ = &keep;
    });
    window::push_gui(gui_component::make(s));

    // mReloadList = 1: loadBezelsAsync
    let weak = Rc::downgrade(&installer);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        |_| api_system::get_batocera_bezels_list(),
        Some(Box::new(move |bezels: Vec<BatoceraBezel>| {
            if let Some(installer) = weak.upgrade() {
                *installer.bezels.borrow_mut() = bezels;
                installer.load_list();
            }
        })),
    )));
}

/// `processBezel`: UPDATE and REMOVE, or INSTALL.
fn process_bezel(installer: &Weak<Installer>, bezel: &BatoceraBezel) {
    if bezel.name.is_empty() {
        return;
    }

    let mut msg_box = GuiSettings::new(&bezel.name);
    msg_box.set_subtitle(&bezel.url);
    let id = msg_box.id();

    let queue = |kind: ContentType| {
        let installer = installer.clone();
        let name = bezel.name.clone();
        Rc::new(move || {
            if kind == ContentType::BezelInstall {
                window::display_notification_message(
                    &format!(
                        "{ICON_DOWNLOAD} {}",
                        locale::fmt(tr("'{}' ADDED TO DOWNLOAD QUEUE"), &[&name])
                    ),
                    -1,
                );
            }
            content_installer::enqueue_script(kind, &name);
            // mReloadList = 2
            if let Some(installer) = installer.upgrade() {
                installer.load_list();
            }
            gui_settings::delete_gui(id);
        }) as Rc<dyn Fn()>
    };

    if bezel.is_installed {
        msg_box.add_entry(
            &format!("{ICON_DOWNLOAD} {}", tr("UPDATE")),
            false,
            Some(queue(ContentType::BezelInstall)),
            false,
            false,
        );
        msg_box.add_entry(
            &format!("{ICON_REMOVE} {}", tr("REMOVE")),
            false,
            Some(queue(ContentType::BezelUninstall)),
            false,
            false,
        );
    } else {
        msg_box.add_entry(
            &format!("{ICON_DOWNLOAD} {}", tr("INSTALL")),
            false,
            Some(queue(ContentType::BezelInstall)),
            false,
            false,
        );
    }

    window::push_gui(gui_component::make(msg_box));
}

/// One system row (`GuiBatoceraBezelEntry`): the icon column, the system's
/// name over the project's URL.
pub(super) struct BezelEntry {
    base: GuiComponentBase,
    image: TextComponent,
    text: TextComponent,
    substring: TextComponent,
    is_pending: bool,
    gap: f32,
    icon_column: f32,
}

impl BezelEntry {
    pub(super) fn new(entry: &BatoceraBezel, full_name: &str, menu_width: f32) -> Self {
        let theme = menu_theme();
        let is_pending = content_installer::is_in_queue(ContentType::BezelInstall, &entry.name)
            || content_installer::is_in_queue(ContentType::BezelUninstall, &entry.name);

        let (icon, icon_opacity, text_opacity, details_opacity) = if is_pending {
            (ICON_PENDING, 120, 150, 120)
        } else if entry.is_installed {
            (ICON_INSTALLED, 255, 255, 192)
        } else {
            (ICON_DOWNLOAD, 255, 255, 192)
        };
        let details = if is_pending {
            tr("CURRENTLY IN DOWNLOAD QUEUE").to_owned()
        } else {
            format!("\u{f0AC}  {}", entry.url)
        };

        let mut image = TextComponent::with_text(
            icon,
            theme.text_font(),
            apply_color_opacity(theme.text_color, icon_opacity),
            Alignment::Center,
        );
        image.set_vertical_alignment(Alignment::Top);
        let mut text = TextComponent::with_text(
            full_name,
            theme.text_font(),
            apply_color_opacity(theme.text_color, text_opacity),
            Alignment::start(),
        );
        text.set_line_spacing(1.5);
        text.set_vertical_alignment(Alignment::Top);
        let mut substring = TextComponent::with_text(
            &details,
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
                42.0 / window_width * menu_width
            } else {
                42.0
            },
        };
        let height = theme.text_font().get_height(1.5) * 1.1
            + theme.text_small_font().get_height(DEFAULT_LINE_SPACING);
        e.set_size(0.0, height);
        e
    }

    /// `isInstallPending`.
    pub(super) fn is_install_pending(&self) -> bool {
        self.is_pending
    }

    fn layout(&mut self) {
        let size = self.base.size();
        let theme = menu_theme();
        let name_height = theme.text_font().get_height(1.5);
        let details_height = theme.text_small_font().get_height(DEFAULT_LINE_SPACING);
        let x = self.icon_column + self.gap;
        let w = (size.x - x).max(0.0);
        self.image.set_position(0.0, 0.0, 0.0);
        self.image.set_size(self.icon_column, name_height);
        self.text.set_position(x, 0.0, 0.0);
        self.text.set_size(w, name_height);
        self.substring.set_position(x, name_height, 0.0);
        self.substring.set_size(w, details_height);
    }
}

impl GuiComponent for BezelEntry {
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
