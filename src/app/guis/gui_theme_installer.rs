//! Batocera's theme downloader (`GuiThemeInstaller`, feature W7 of the
//! Batocera inventory) and the DOWNLOADS part of its UPDATES & DOWNLOADS
//! menu, re-implemented from their behavior. Not part of RetroPie ES.
//!
//! THEMES DOWNLOADER lists the themes of Batocera's public theme list
//! with three tabs (All, Installed, Available). Each row shows an icon
//! (installed or to download), the name, the author, the size, the last
//! update with its "up to date" stars, the repository, and a preview
//! downloaded from the list's server ([`WebImageComponent`], cached 10
//! minutes as in Batocera). A on a row opens a popup: INSTALL, or UPDATE
//! and REMOVE (not for the theme in use). Installs and removals go to the
//! background queue ([`content_installer`]): the rows of queued themes
//! say so and cannot be chosen again; when an item is done the list is
//! refreshed, and updating the theme in use reloads the views with it.
//!
//! Built on ES's menu ([`GuiSettings`] with tabs) rather than Batocera's
//! wider window, so it keeps ES's menu look.
//!
//! Cost: nothing until opened. Opening: one download of the list (about
//! 100 KB) on the shared background worker, one listing per theme folder,
//! one row per theme; the previews of the rows on screen are downloaded
//! when first drawn (one transfer each), and the list's rows are updated
//! every frame while it is open (for the previews), as in Batocera.
//!
//! [`WebImageComponent`]: crate::core::components::web_image_component::WebImageComponent

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::gui_loading::GuiLoading;
use super::gui_settings::{GuiSettings, delete_gui};
use crate::app::content_installer::{
    self, BatoceraTheme, ContentInstalledListener, ContentType, InstalledThemes,
};
use crate::core::components::component_list::{ComponentListRow, UpdateType};
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::{apply_color_opacity, menu_theme};
use crate::core::components::text_component::TextComponent;
use crate::core::components::web_image_component::WebImageComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::locale::{self, tr};
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::settings;
use crate::core::window;

/// The download icon (``).
const ICON_DOWNLOAD: &str = "\u{F019}";
/// The installed icon (``).
const ICON_INSTALLED: &str = "\u{F058}";
/// The icon of the queued theme in use (``).
const ICON_PENDING_CURRENT: &str = "\u{F05E}";
/// The icon of a queued theme (``).
const ICON_PENDING: &str = "\u{F04B}";
/// The removal icon (``).
const ICON_REMOVE: &str = "\u{F014}";

/// Seconds a downloaded preview stays cached (Batocera's 10 minutes).
const PREVIEW_CACHE_LIFETIME: f64 = 600.0;

/// Batocera's `mSubstring->setOpacity(192)`.
const DETAILS_OPACITY: u8 = 192;

// ---------------------------------------------------------------------------
// UPDATES & DOWNLOADS
// ---------------------------------------------------------------------------

/// `openUpdatesSettings` off MiSTer: the DOWNLOADS group (Batocera's
/// software updates are its own distribution's; on MiSTer the native
/// updater's screen hosts these rows).
pub fn open_updates_and_downloads() {
    let mut s = GuiSettings::new(tr("UPDATES & DOWNLOADS"));
    add_downloads_rows(&mut s);
    window::push_gui(gui_component::make(s));
}

/// The DOWNLOADS group of UPDATES & DOWNLOADS: THEMES.
pub fn add_downloads_rows(s: &mut GuiSettings) {
    s.add_group(tr("DOWNLOADS"));
    s.add_entry(tr("THEMES"), true, Some(Rc::new(open)), false, false);
}

/// Whether `addr` reaches past this machine (`getIpAddress` is not "NOT
/// CONNECTED"): not loopback, not IPv6 link-local.
fn usable_address(addr: std::net::IpAddr) -> bool {
    match addr {
        std::net::IpAddr::V4(a) => !a.is_loopback() && !a.is_unspecified(),
        std::net::IpAddr::V6(a) => {
            !a.is_loopback() && !a.is_unspecified() && (a.segments()[0] & 0xffc0) != 0xfe80
        }
    }
}

/// Whether an interface name is a network link (`queryIPAddress`'s
/// filter: Ethernet, Wi-Fi, USB or peer-to-peer links).
fn is_link_name(name: &str) -> bool {
    ["eth", "wlan", "mlan", "en", "wl", "p2p", "usb"]
        .iter()
        .any(|n| name.contains(n))
}

/// `checkNetwork`'s test (`getIpAddress` is not "NOT CONNECTED"): a
/// network link has an IPv4 or non-link-local IPv6 address (`getifaddrs`,
/// no I/O).
fn is_connected() -> bool {
    #[cfg(test)]
    if let Some(connected) = tests::CONNECTED.get() {
        return connected;
    }

    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: ifap is a valid out pointer; the list is freed below.
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
        // unknown: let the download tell
        return true;
    }
    let mut connected = false;
    let mut cur = ifap;
    while !cur.is_null() {
        // SAFETY: cur is a node of the list getifaddrs returned.
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: ifa_name is a C string of the list.
        let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) };
        if !is_link_name(&name.to_string_lossy()) {
            continue;
        }
        // SAFETY: ifa_addr points to a sockaddr of the family it says.
        let addr = unsafe {
            match i32::from((*ifa.ifa_addr).sa_family) {
                libc::AF_INET => {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(
                        u32::from_be(sin.sin_addr.s_addr),
                    )))
                }
                libc::AF_INET6 => {
                    let sin6 = &*(ifa.ifa_addr as *const libc::sockaddr_in6);
                    Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(
                        sin6.sin6_addr.s6_addr,
                    )))
                }
                _ => None,
            }
        };
        if addr.is_some_and(usable_address) {
            connected = true;
            break;
        }
    }
    // SAFETY: ifap came from getifaddrs.
    unsafe { libc::freeifaddrs(ifap) };
    connected
}

// ---------------------------------------------------------------------------
// GuiThemeInstaller
// ---------------------------------------------------------------------------

/// Whether `theme` is the theme set in use (the `ThemeSet` setting names
/// its folder or the theme, ignoring case).
fn is_current_theme(theme: &BatoceraTheme) -> bool {
    let current = settings::get_string("ThemeSet").to_lowercase();
    current == theme.folder_name().to_lowercase() || current == theme.name.to_lowercase()
}

/// The open installer: its themes and its menu.
struct Installer {
    menu: Weak<RefCell<MenuComponent>>,
    themes: RefCell<Vec<BatoceraTheme>>,
    /// Kept alive with the installer (`UnregisterNotify` when dropped).
    listener: RefCell<Option<Rc<ContentInstalledListener>>>,
}

impl Installer {
    /// `loadList`: the rows of the current tab, the cursor kept on the
    /// same row number.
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

        let tab = menu.get_tab_index();
        let idx = menu.get_cursor_index();
        menu.clear();

        let width = menu.get_size().x;
        let mut i = 0;
        for theme in self.themes.borrow().iter() {
            if tab == 1 && !theme.is_installed {
                continue;
            }
            if tab == 2 && theme.is_installed {
                continue;
            }

            let entry = ThemeEntry::new(theme, width);
            let pending = entry.is_install_pending();
            let current = entry.is_current_theme();
            let height = entry.get_size().y;

            let mut row = ComponentListRow::new();
            row.add_element(gui_component::make(entry), true, true);
            if !theme.image.is_empty() {
                row.add_element(
                    gui_component::make(PreviewBox::new(&theme.image, width, height)),
                    false,
                    false,
                );
            }
            if !pending {
                let this = Rc::downgrade(self);
                let theme = theme.clone();
                row.make_accept_input_handler(move || process_theme(&this, &theme, current));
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

    /// `OnContentInstalled`: the installed states read again and the list
    /// rebuilt; the theme in use updated reloads everything with it.
    fn on_content_installed(self: &Rc<Self>, kind: ContentType, name: &str, success: bool) {
        if !matches!(
            kind,
            ContentType::ThemeInstall | ContentType::ThemeUninstall
        ) {
            return;
        }

        let installed = InstalledThemes::scan(&content_installer::theme_folders());
        let mut reload_current = false;
        for theme in self.themes.borrow_mut().iter_mut() {
            theme.is_installed = installed.contains(theme);
            if theme.name == name && success && is_current_theme(theme) {
                reload_current = true;
            }
        }
        self.load_list();

        if reload_current {
            // closes every GUI, then reads the systems and the theme again
            super::gui_menu::ext::reload_all_games(false);
        }
    }
}

/// `GuiThemeInstaller(window)`: checks the network, then opens the
/// installer and downloads the theme list behind a "PLEASE WAIT" popup.
pub fn open() {
    if !is_connected() {
        window::push_gui(gui_component::make(GuiMsgBox::new(tr(
            "YOU ARE NOT CONNECTED TO A NETWORK",
        ))));
        return;
    }

    let mut s = GuiSettings::new_tabbed(tr("THEMES DOWNLOADER"));
    s.set_subtitle(tr("SELECT THEMES TO INSTALL/REMOVE"));
    s.add_tab("All", "0", true);
    s.add_tab("Installed", "1", false);
    s.add_tab("Available", "2", false);
    // the previews of every row download and appear (Batocera's
    // UPDATE_ALWAYS)
    s.set_update_type(UpdateType::Always);

    let installer = Rc::new(Installer {
        menu: Rc::downgrade(s.menu()),
        themes: RefCell::new(Vec::new()),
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

    // the menu owns the installer through its tab callback
    let tabs = installer.clone();
    s.set_on_tab_index_changed(move || tabs.load_list());
    installer.load_list();
    window::push_gui(gui_component::make(s));

    // loadThemesAsync
    let url = content_installer::get_themes_url();
    let folders = content_installer::theme_folders();
    let weak = Rc::downgrade(&installer);
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLEASE WAIT"),
        move |_| content_installer::get_themes_list(&url, &folders),
        Some(Box::new(
            move |themes: Result<Vec<BatoceraTheme>, String>| {
                let Some(installer) = weak.upgrade() else {
                    return;
                };
                match themes {
                    Ok(themes) => {
                        *installer.themes.borrow_mut() = themes;
                        installer.load_list();
                    }
                    // Batocera shows an empty list without a word
                    Err(e) => {
                        log::error!("GuiThemeInstaller: cannot get the theme list: {e}");
                        window::push_gui(gui_component::make(GuiMsgBox::new(&format!(
                            "{}: {}",
                            tr("AN ERROR OCCURRED"),
                            e.to_uppercase()
                        ))));
                    }
                }
            },
        )),
    )));
}

/// `processTheme`: the INSTALL, or UPDATE and REMOVE, popup of `theme`.
fn process_theme(installer: &Weak<Installer>, theme: &BatoceraTheme, is_current_theme: bool) {
    if theme.name.is_empty() {
        return;
    }

    let mut msg_box = GuiSettings::new(&theme.name);
    msg_box.set_subtitle(&theme.url);
    let id = msg_box.id();

    let queue = |kind: ContentType, label: &str| {
        let installer = installer.clone();
        let theme = theme.clone();
        let label = label.to_owned();
        Rc::new(move || {
            if kind == ContentType::ThemeInstall {
                window::display_notification_message(
                    &format!(
                        "{ICON_DOWNLOAD} {}",
                        locale::fmt(tr("'{}' ADDED TO DOWNLOAD QUEUE"), &[&theme.name])
                    ),
                    -1,
                );
            }
            content_installer::enqueue(kind, &theme);
            log::debug!("GuiThemeInstaller: {label} {}", theme.name);

            // mReloadList = 2
            if let Some(installer) = installer.upgrade() {
                installer.load_list();
            }
            delete_gui(id);
        }) as Rc<dyn Fn()>
    };

    if theme.is_installed {
        msg_box.add_entry(
            &format!("{ICON_DOWNLOAD} UPDATE"),
            false,
            Some(queue(ContentType::ThemeInstall, "update")),
            false,
            false,
        );
        if !is_current_theme {
            // Lean: Batocera deletes the theme on the UI thread (the
            // screen freezes while a large theme is deleted from the SD
            // card); here the removal is queued like an install
            msg_box.add_entry(
                &format!("{ICON_REMOVE} REMOVE"),
                false,
                Some(queue(ContentType::ThemeUninstall, "remove")),
                false,
                false,
            );
        }
    } else {
        msg_box.add_entry(
            &format!("{ICON_DOWNLOAD} {}", tr("INSTALL")),
            false,
            Some(queue(ContentType::ThemeInstall, "install")),
            false,
            false,
        );
    }

    window::push_gui(gui_component::make(msg_box));
}

// ---------------------------------------------------------------------------
// GuiBatoceraThemeEntry
// ---------------------------------------------------------------------------

/// The height of a theme row (`GuiBatoceraThemeEntry`'s `itemHeight`).
fn item_height() -> f32 {
    let theme = menu_theme();
    let h = (theme.text_font().get_height(DEFAULT_LINE_SPACING)
        + theme.text_small_font().get_height(DEFAULT_LINE_SPACING) * 3.0)
        * 1.15;
    h.max(renderer::get_screen_height() as f32 * 0.132)
}

/// The preview's share of the menu width (`refImageWidth`: a 16:9 box as
/// high as the row, at most 24 %).
fn preview_width_ratio(item_height: f32, menu_width: f32) -> f32 {
    if menu_width <= 0.0 {
        return 0.24;
    }
    (item_height / menu_width * 1.7777).min(0.24)
}

/// The text of a row's second part: author, size, last update and stars,
/// repository; the theme in use or a queued theme say so.
pub fn details_text(theme: &BatoceraTheme, current: bool, pending: bool) -> String {
    if pending && !current {
        return tr("CURRENTLY IN DOWNLOAD QUEUE").to_owned();
    }

    let mut details = format!("\u{f007}  {}", theme.author);
    if theme.size > 0 {
        details += &format!("  \u{f019}  {}Mb", theme.size);
    }
    if !theme.last_update.is_empty() {
        details += &format!("\n\u{f073}  {}  ", theme.last_update);
        for _ in 0..theme.up_to_date.max(0) {
            details += "\u{f006} ";
        }
    }
    details += &format!("\n\u{f0AC}  {}", theme.url);

    if current {
        details = format!("\u{f05A}  {}  {details}", tr("CURRENT THEME"));
    }
    details
}

/// One theme row (`GuiBatoceraThemeEntry` without its preview, which is
/// the row's second element so it is not inverted with the selection):
/// the icon column, then the name over the details.
pub struct ThemeEntry {
    base: GuiComponentBase,
    image: TextComponent,
    text: TextComponent,
    substring: TextComponent,
    is_pending: bool,
    is_current_theme: bool,
    /// The gap between the icon column and the texts (1.5 % of the menu).
    gap: f32,
}

impl ThemeEntry {
    /// Batocera's icon column: 42 pixels.
    const ICON_COLUMN: f32 = 42.0;

    pub fn new(entry: &BatoceraTheme, menu_width: f32) -> Self {
        let theme = menu_theme();

        let is_pending = content_installer::is_in_queue(ContentType::ThemeInstall, &entry.name)
            || content_installer::is_in_queue(ContentType::ThemeUninstall, &entry.name);
        let is_current_theme = is_current_theme(entry);

        let icon = match (is_pending, is_current_theme, entry.is_installed) {
            (true, true, _) => ICON_PENDING_CURRENT,
            (true, false, _) => ICON_PENDING,
            (false, _, true) => ICON_INSTALLED,
            (false, _, false) => ICON_DOWNLOAD,
        };
        let (icon_opacity, text_opacity, details_opacity) = if is_pending {
            (120, 150, 120)
        } else {
            (255, 255, DETAILS_OPACITY)
        };

        let mut image = TextComponent::with_text(
            icon,
            theme.text_font(),
            apply_color_opacity(theme.text_color, icon_opacity),
            Alignment::Center,
        );
        image.set_vertical_alignment(Alignment::Top);

        let mut text = TextComponent::with_text(
            &entry.name.replace('_', " "),
            theme.text_font(),
            apply_color_opacity(theme.text_color, text_opacity),
            Alignment::start(),
        );
        text.set_line_spacing(1.5);
        text.set_vertical_alignment(Alignment::Top);

        let mut substring = TextComponent::with_text(
            &details_text(entry, is_current_theme, is_pending),
            theme.text_small_font(),
            apply_color_opacity(theme.text_color, details_opacity),
            Alignment::start(),
        );
        substring.set_vertical_alignment(Alignment::Top);

        let mut e = Self {
            base: GuiComponentBase::new(),
            image,
            text,
            substring,
            is_pending,
            is_current_theme,
            gap: 0.015 * menu_width,
        };
        e.set_size(0.0, item_height());
        e
    }

    /// `isInstallPending`.
    pub fn is_install_pending(&self) -> bool {
        self.is_pending
    }

    /// `isCurrentTheme`.
    pub fn is_current_theme(&self) -> bool {
        self.is_current_theme
    }

    /// The icon, name and details components.
    pub fn texts(&self) -> (&TextComponent, &TextComponent, &TextComponent) {
        (&self.image, &self.text, &self.substring)
    }

    /// The grid's layout: icon column, a 1.5 % gap, the texts.
    fn layout(&mut self) {
        let size = self.base.size();
        let theme = menu_theme();
        let name_height = theme.text_font().get_height(1.5);
        let details_height = theme
            .text_small_font()
            .size_text(self.substring.text(), DEFAULT_LINE_SPACING)
            .y;
        // the first grid row centers the texts vertically
        let top = ((size.y - name_height - details_height) / 2.0).max(0.0);

        let x = Self::ICON_COLUMN + self.gap;
        let w = (size.x - x).max(0.0);

        self.image.set_position(0.0, top, 0.0);
        self.image.set_size(Self::ICON_COLUMN, name_height);
        self.text.set_position(x, top, 0.0);
        self.text.set_size(w, name_height);
        self.substring.set_position(x, top + name_height, 0.0);
        self.substring.set_size(w, details_height);
    }
}

impl GuiComponent for ThemeEntry {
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

/// The preview of a theme row: a box of `refImageWidth` of the menu (plus
/// Batocera's 0.2 % gap) and the row's height, the screenshot centered in
/// it at most 85 % of the row high.
pub struct PreviewBox {
    base: GuiComponentBase,
    image: WebImageComponent,
    /// The gap before the picture (0.2 % of the menu).
    gap: f32,
}

impl PreviewBox {
    pub fn new(url: &str, menu_width: f32, item_height: f32) -> Self {
        let ratio = preview_width_ratio(item_height, menu_width);
        let max_size = Vec2::new(menu_width * ratio, item_height * 0.85);

        let mut image = WebImageComponent::with_cache_lifetime(PREVIEW_CACHE_LIFETIME);
        image.image_mut().set_max_size_v(max_size);
        image.set_origin(0.5, 0.5);
        image.set_image(url, false);

        let gap = menu_width * 0.002;
        let mut b = Self {
            base: GuiComponentBase::new(),
            image,
            gap,
        };
        b.set_size(max_size.x + gap, item_height);
        b
    }

    /// The screenshot.
    pub fn image(&self) -> &WebImageComponent {
        &self.image
    }

    /// The picture's center: the middle of the box after the gap.
    fn center_image(&mut self) {
        let size = self.base.size();
        let x = self.gap + (size.x - self.gap) / 2.0;
        self.image.set_position(x, size.y / 2.0, 0.0);
    }
}

impl GuiComponent for PreviewBox {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.center_image();
    }

    fn update(&mut self, delta_time: i32) {
        self.image.update(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.image.render(&trans);
    }

    fn on_show(&mut self) {
        self.image.on_show();
    }

    fn on_hide(&mut self) {
        self.image.on_hide();
    }
}

#[cfg(test)]
mod tests;
