//! A gamepad file and folder picker (Batocera's `GuiFileBrowser`).
//!
//! A menu listing one folder: `..` first, then the subfolders, then the
//! files of the requested kinds ([`FileTypes`]), each group sorted by name
//! ignoring case; hidden entries (names starting with `.`) are left out.
//! The subtitle shows the folder. A on a folder opens it, A on a file
//! picks it; START picks the selected entry (or, when picking a folder,
//! the folder shown); Y goes to the parent folder, X (or the RESET
//! button) picks nothing (an empty path), SELECT goes to the screenshots
//! folder, B closes. Picking remembers the folder in the
//! `LastFileBrowserFolder` setting, where the next browser without a
//! valid start folder opens.
//!
//! Cost: nothing until opened; then one `readdir` per folder shown (plus a
//! `stat` per symbolic link, to know whether it points to a folder), and
//! one menu row per entry. Rows are laid out once per folder, and only the
//! visible ones are drawn.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::app::guis::gui_settings::system_help_style;
use crate::core::components::menu_component::MenuComponent;
use crate::core::components::menu_theme::full_screen_menus;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale::tr;
use crate::core::paths;
use crate::core::renderer;
use crate::core::settings;
use crate::core::utils::{file_system_util, string_util};
use crate::core::window;

/// `GuiFileBrowser::FileTypes`: the kinds of files listed (bit flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileTypes(pub u32);

impl FileTypes {
    /// `.jpg`, `.png`, `.gif`, `.svg`.
    pub const IMAGES: Self = Self(1);
    /// `.pdf`, `.cbz`.
    pub const MANUALS: Self = Self(2);
    /// `.mp4`, `.avi`, `.mkv`, `.webm`.
    pub const VIDEO: Self = Self(4);
    /// Folders only: the browser picks a folder.
    pub const DIRECTORY: Self = Self(8);
    /// Every file.
    pub const FILES: Self = Self(16);
    #[cfg(test)]
    pub const ALL: Self = Self(255);

    /// Whether every flag of `other` is set.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for FileTypes {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// `std::function<void(const std::string&)>`: receives the picked path
/// (empty for RESET).
pub type OkCallback = Rc<dyn Fn(&str)>;

/// `Utils::FileSystem::FileInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    pub path: String,
    pub hidden: bool,
    pub directory: bool,
}

/// `Utils::FileSystem::getDirectoryFiles`: the entries of `path`, from one
/// `readdir` (the entry type comes with it; a symbolic link is followed
/// with a `stat` to know whether it is a folder).
pub fn get_directory_files(path: &str) -> Vec<FileInfo> {
    let path = file_system_util::get_generic_path(path);
    if path.is_empty() {
        // opendir("") fails
        return Vec::new();
    }
    let Ok(dir) = std::fs::read_dir(&path) else {
        return Vec::new();
    };

    let mut list = Vec::new();
    for entry in dir.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let full_name = file_system_util::get_generic_path(&format!("{path}/{name}"));
        let directory = match entry.file_type() {
            Ok(t) if t.is_symlink() => std::fs::metadata(&full_name).is_ok_and(|m| m.is_dir()),
            Ok(t) => t.is_dir(),
            Err(_) => false,
        };
        list.push(FileInfo {
            hidden: name.starts_with('.'),
            path: full_name,
            directory,
        });
    }
    list
}

/// `Paths::getScreenShotPath()` (`screenshots` in `emulationstation.ini`).
/// Unset (the default), the home folder stands in for it: Batocera shows an
/// empty browser there.
fn screenshots_path() -> String {
    let path = paths::get().screenshots.clone();
    if path.is_empty() {
        return file_system_util::get_home_path();
    }
    path
}

/// The folder above `path`. `getParent` gives `""` for a folder of the
/// root (`/media` → `""`), a dead end in the browser: the root instead.
fn parent_of(path: &str) -> String {
    let parent = file_system_util::get_parent(path);
    if parent.is_empty() && path.starts_with('/') && path != "/" {
        return "/".to_owned();
    }
    parent
}

/// Whether `path` is the top of the tree (no `..` row, Y does nothing).
fn is_root(path: &str) -> bool {
    path == "\\" || path == "/" || path.is_empty()
}

/// The icon a file of `ext` (lowercase, with its dot) gets in a browser
/// listing `types`; `None` when such files are not listed.
///
/// Batocera bug fixed: extensions are compared ignoring case (Batocera
/// left out `IMAGE.JPG`).
fn file_icon(types: FileTypes, ext: &str) -> Option<&'static str> {
    let mut icon = None;

    if types.contains(FileTypes::IMAGES) && matches!(ext, ".jpg" | ".png" | ".gif" | ".svg") {
        icon = Some(IMAGE_ICON);
    }

    if types.contains(FileTypes::MANUALS) && matches!(ext, ".pdf" | ".cbz") {
        icon = Some(DOCUMENT_ICON);
    }

    if types.contains(FileTypes::VIDEO) && matches!(ext, ".mp4" | ".avi" | ".mkv" | ".webm") {
        icon = Some(VIDEO_ICON);
    }

    if types.contains(FileTypes::FILES) {
        icon = Some(DOCUMENT_ICON);
    }

    icon
}

// Batocera prefixes the entries with FontAwesome glyphs (U+F0A0 drive,
// U+F07C folder, U+F03E image, U+F03D video, U+F02D document). The menu
// font has no such glyphs until the icon font arrives: the files get no
// prefix, and the folders end with a `/` so they stay distinguishable from
// the files.
const IMAGE_ICON: &str = "";
const VIDEO_ICON: &str = "";
const DOCUMENT_ICON: &str = "";

/// The label of a folder row.
fn folder_label(name: &str) -> String {
    format!("{name}/")
}

/// `LastFileBrowserFolder`: the folder of the last pick (not saved while
/// empty).
const LAST_FOLDER: &str = "LastFileBrowserFolder";

/// The browser's state, shared with the row callbacks.
struct BrowserState {
    id: ComponentId,
    current_path: String,
    selected_file: String,
    types: FileTypes,
    /// The extensions `FILES` lists; empty: every file.
    extensions: Vec<String>,
    ok_callback: Option<OkCallback>,
}

/// `class GuiFileBrowser`.
pub struct GuiFileBrowser {
    base: GuiComponentBase,

    menu: Rc<RefCell<MenuComponent>>,
    state: Rc<RefCell<BrowserState>>,
}

impl GuiFileBrowser {
    /// `GuiFileBrowser(window, startPath, selectedFile, types = IMAGES,
    /// okCallback = nullptr, title = "")`.
    pub fn new(
        start_path: &str,
        selected_file: &str,
        types: FileTypes,
        ok_callback: Option<OkCallback>,
        title: &str,
    ) -> Self {
        Self::new_of(start_path, selected_file, types, &[], ok_callback, title)
    }

    /// [`Self::new`], with `extensionFilter`: `FILES` lists the files with
    /// one of `extensions` (`.zip`, matched without case), every file when
    /// empty.
    #[must_use]
    pub fn new_of(
        start_path: &str,
        selected_file: &str,
        types: FileTypes,
        extensions: &[String],
        ok_callback: Option<OkCallback>,
        title: &str,
    ) -> Self {
        let base = GuiComponentBase::new();
        let id = base.id();
        let menu = gui_component::make(MenuComponent::new(if title.is_empty() {
            tr("FILE BROWSER")
        } else {
            title
        }));
        let has_callback = ok_callback.is_some();
        let state = Rc::new(RefCell::new(BrowserState {
            id,
            current_path: String::new(),
            selected_file: if selected_file.is_empty() {
                String::new()
            } else {
                file_system_util::get_canonical_path(selected_file)
            },
            types,
            extensions: extensions.to_vec(),
            ok_callback,
        }));

        let mut gui = Self { base, menu, state };
        gui.base.add_child(gui.menu.clone());

        if has_callback {
            // Batocera bug fixed: the RESET button's help said "back"
            let state = Rc::downgrade(&gui.state);
            gui.menu
                .borrow_mut()
                .add_button(tr("RESET"), "reset", move || {
                    if let Some(state) = state.upgrade() {
                        on_ok(&state, "");
                    }
                });
        }

        gui.menu
            .borrow_mut()
            .add_button(tr("BACK"), "back", move || window::remove_gui(id));

        let start = if start_path.is_empty() || !file_system_util::is_directory(start_path) {
            let mut current = settings::get_string_or(LAST_FOLDER, "");
            if current.is_empty() || !file_system_util::is_directory(&current) {
                current = screenshots_path();
            }
            current
        } else {
            start_path.to_owned()
        };
        navigate_to(&gui.menu, &gui.state, &start);
        gui
    }

    /// The folder shown.
    #[cfg(test)]
    pub fn current_path(&self) -> String {
        self.state.borrow().current_path.clone()
    }

    /// `mMenu`.
    #[cfg(test)]
    pub fn menu(&self) -> &Rc<RefCell<MenuComponent>> {
        &self.menu
    }
}

/// Runs `f` with the menu and state after the current event (the rows call
/// back while the menu handles the input).
fn deferred(
    menu: &Weak<RefCell<MenuComponent>>,
    state: &Weak<RefCell<BrowserState>>,
    f: impl Fn(&Rc<RefCell<MenuComponent>>, &Rc<RefCell<BrowserState>>) + 'static,
) -> Rc<dyn Fn()> {
    let menu = menu.clone();
    let state = state.clone();
    let f = Rc::new(f);
    Rc::new(move || {
        let f = f.clone();
        let menu = menu.clone();
        let state = state.clone();
        window::defer(move || {
            if let (Some(menu), Some(state)) = (menu.upgrade(), state.upgrade()) {
                f(&menu, &state);
            }
        });
    })
}

/// `navigateTo`: lists `path`.
fn navigate_to(menu: &Rc<RefCell<MenuComponent>>, state: &Rc<RefCell<BrowserState>>, path: &str) {
    state.borrow_mut().current_path = path.to_owned();
    let (current_path, selected_file, types, extensions) = {
        let s = state.borrow();
        (
            s.current_path.clone(),
            s.selected_file.clone(),
            s.types,
            s.extensions.clone(),
        )
    };

    let weak_menu = Rc::downgrade(menu);
    let weak_state = Rc::downgrade(state);

    let mut m = menu.borrow_mut();
    m.clear();
    m.set_subtitle(&current_path);

    let mut files = get_directory_files(&current_path);

    if !is_root(&current_path) {
        let parent = parent_of(&current_path);
        m.add_entry(
            "..",
            false,
            Some(deferred(&weak_menu, &weak_state, move |menu, state| {
                navigate_to(menu, state, &parent)
            })),
            false,
            false,
            "",
            true,
        );
    }

    files.sort_by_cached_key(|f| string_util::to_lower(&file_system_util::get_file_name(&f.path)));

    for file in files.iter().filter(|f| f.directory && !f.hidden) {
        let name = file_system_util::get_file_name(&file.path);

        let is_selected = types == FileTypes::DIRECTORY && selected_file == file.path;

        let target = file_system_util::get_generic_path(&format!("{current_path}/{name}"));
        m.add_entry(
            &folder_label(&name),
            false,
            Some(deferred(&weak_menu, &weak_state, move |menu, state| {
                navigate_to(menu, state, &target)
            })),
            is_selected,
            false,
            &file.path,
            false,
        );
    }

    if types != FileTypes::DIRECTORY {
        for file in files.iter().filter(|f| !f.directory && !f.hidden) {
            let ext = string_util::to_lower(&file_system_util::get_extension(&file.path));
            let Some(icon) = file_icon(types, &ext) else {
                continue;
            };
            if !extensions.is_empty() && !extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
                continue;
            }

            let is_selected = selected_file == file.path;

            let path = file.path.clone();
            let ok_state = weak_state.clone();
            m.add_entry(
                &format!("{icon}{}", file_system_util::get_file_name(&file.path)),
                false,
                Some(Rc::new(move || {
                    if let Some(state) = ok_state.upgrade() {
                        on_ok(&state, &path);
                    }
                })),
                is_selected,
                false,
                &file.path,
                false,
            );
        }
    }

    // centerWindow
    if full_screen_menus() {
        // Batocera: full-screen menus (a `batocera` menu theme)
        m.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
    } else {
        let w = m.get_size().x;
        m.set_size(w, renderer::get_screen_height() as f32 * 0.875);
    }
    let size = m.get_size();
    m.set_position(
        (renderer::get_screen_width() as f32 - size.x) / 2.0,
        (renderer::get_screen_height() as f32 - size.y) / 2.0,
        0.0,
    );
}

/// `onOk`: remembers the folder, hands `path` to the callback and closes
/// the browser.
fn on_ok(state: &Rc<RefCell<BrowserState>>, path: &str) {
    let (id, current_path, callback) = {
        let s = state.borrow();
        (s.id, s.current_path.clone(), s.ok_callback.clone())
    };

    if file_system_util::is_directory(&current_path)
        && settings::get_string_or(LAST_FOLDER, "") != current_path
    {
        settings::set_string_unless_default(LAST_FOLDER, &current_path, "");
        settings::save_file();
    }

    if let Some(callback) = callback {
        callback(path);
    }

    window::remove_gui(id);
}

impl GuiComponent for GuiFileBrowser {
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

        let current_path = self.state.borrow().current_path.clone();

        if config.is_mapped_to(crate::core::input_config::button_y(), input) && input.value != 0 {
            if !is_root(&current_path) {
                navigate_to(&self.menu, &self.state, &parent_of(&current_path));
            }

            return true;
        }

        if input.value != 0
            && (config.is_mapped_like("left", input) || config.is_mapped_like("right", input))
        {
            self.menu.borrow_mut().set_cursor_to_buttons();
            return true;
        }

        if input.value != 0 && config.is_mapped_to(crate::core::input_config::button_back(), input)
        {
            window::remove_gui(self.id());
            return true;
        }

        let (types, has_callback) = {
            let s = self.state.borrow();
            (s.types, s.ok_callback.is_some())
        };

        if config.is_mapped_to("start", input) && input.value != 0 {
            let size = self.menu.borrow().size();
            if size != 0 && has_callback {
                let path = self.menu.borrow().get_selected();

                if types == FileTypes::DIRECTORY && path.is_empty() {
                    on_ok(&self.state, &current_path);
                } else if !path.is_empty()
                    && (types == FileTypes::DIRECTORY || !file_system_util::is_directory(&path))
                {
                    on_ok(&self.state, &path);
                }
            }

            return true;
        }

        if config.is_mapped_to(crate::core::input_config::button_x(), input)
            && input.value != 0
            && has_callback
        {
            on_ok(&self.state, "");
            return true;
        }

        // Batocera bug fixed: SELECT reloaded the folder on release too.
        if config.is_mapped_to("select", input) && input.value != 0 {
            navigate_to(&self.menu, &self.state, &screenshots_path());
            return true;
        }

        false
    }

    fn get_help_style(&mut self) -> HelpStyle {
        system_help_style()
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = self.menu.borrow_mut().get_help_prompts();

        if self.state.borrow().ok_callback.is_some() {
            prompts.push(("x".to_owned(), "reset".to_owned()));
        }

        prompts.push((
            crate::core::input_config::button_back().to_owned(),
            "close".to_owned(),
        ));
        prompts.push(("y".to_owned(), "parent folder".to_owned()));
        prompts.push(("select".to_owned(), "screenshots folder".to_owned()));
        prompts.push(("start".to_owned(), "select".to_owned()));

        prompts
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::app::guis::gui_settings::test_util::{
        Env, KEY_A, KEY_B, KEY_DOWN, KEY_RIGHT, KEY_START, labels, top_is,
    };
    use crate::core::backend::keycodes::{SDLK_SPACE, SDLK_x, SDLK_y};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};

    /// `env`'s keyboard, plus X, Y and SELECT.
    fn press(env: &Env, key: i32) {
        for (name, id) in [("x", SDLK_x), ("y", SDLK_y), ("select", SDLK_SPACE)] {
            env.config.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        env.press(key);
    }

    /// A folder with a subfolder, a hidden file, images, a video, a manual
    /// and a text file.
    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        std::fs::create_dir(p.join("sub")).unwrap();
        std::fs::create_dir(p.join("Another")).unwrap();
        std::fs::create_dir(p.join(".hidden_dir")).unwrap();
        for f in [
            "b.jpg",
            "A.PNG",
            ".hidden.png",
            "clip.mp4",
            "manual.pdf",
            "notes.txt",
        ] {
            std::fs::write(p.join(f), b"x").unwrap();
        }
        std::os::unix::fs::symlink(p.join("sub"), p.join("link")).unwrap();
        dir
    }

    fn open(start: &str, selected: &str, types: FileTypes) -> Rc<RefCell<Vec<String>>> {
        let picked = Rc::new(RefCell::new(Vec::new()));
        let p = picked.clone();
        let browser = GuiFileBrowser::new(
            start,
            selected,
            types,
            Some(Rc::new(move |path: &str| {
                p.borrow_mut().push(path.to_owned())
            })),
            "pick",
        );
        window::push_gui(gui_component::make(browser));
        window::flush_deferred();
        picked
    }

    fn top_menu() -> Rc<RefCell<MenuComponent>> {
        let top = window::peek_gui().unwrap();
        let top = top.borrow();
        top.as_any()
            .downcast_ref::<GuiFileBrowser>()
            .unwrap()
            .menu()
            .clone()
    }

    fn current() -> String {
        let top = window::peek_gui().unwrap();
        let top = top.borrow();
        top.as_any()
            .downcast_ref::<GuiFileBrowser>()
            .unwrap()
            .current_path()
    }

    #[test]
    fn lists_folders_then_matching_files() {
        let _env = Env::new();
        let dir = tree();
        let root = dir.path().to_str().unwrap();
        let _ = open(root, "", FileTypes::IMAGES);
        let menu = top_menu();
        assert_eq!(
            labels(&menu),
            ["..", "Another/", "link/", "sub/", "A.PNG", "b.jpg"]
        );
        assert_eq!(menu.borrow().subtitle().as_deref(), Some(root));
        assert_eq!(menu.borrow().title().borrow().text(), "PICK");
        // 87.5 % of the screen high, centered
        assert_eq!(menu.borrow().get_size().y, 720.0 * 0.875);
        let x = (1280.0 - menu.borrow().get_size().x) / 2.0;
        assert_eq!(menu.borrow().get_position().x, x);

        window::remove_gui(window::peek_gui_id().unwrap());
        let _ = open(root, "", FileTypes::VIDEO | FileTypes::MANUALS);
        assert_eq!(
            labels(&top_menu()),
            ["..", "Another/", "link/", "sub/", "clip.mp4", "manual.pdf"]
        );
        window::remove_gui(window::peek_gui_id().unwrap());
        let _ = open(root, "", FileTypes::FILES);
        assert_eq!(labels(&top_menu()).len(), 9);
        window::remove_gui(window::peek_gui_id().unwrap());
        let _ = open(root, "", FileTypes::DIRECTORY);
        assert_eq!(labels(&top_menu()), ["..", "Another/", "link/", "sub/"]);
    }

    #[test]
    fn navigation_and_picking() {
        let env = Env::new();
        let dir = tree();
        let root = dir.path().to_str().unwrap().to_owned();
        let picked = open(&root, &format!("{root}/b.jpg"), FileTypes::IMAGES);
        let menu = top_menu();
        // the selected file has the cursor
        assert_eq!(menu.borrow().get_selected(), format!("{root}/b.jpg"));

        // Y: the parent folder; A on a folder opens it
        press(&env, SDLK_y);
        assert_eq!(current(), file_system_util::get_parent(&root));
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();

        let picked2 = open(&root, "", FileTypes::IMAGES);
        press(&env, KEY_DOWN); // Another
        press(&env, KEY_DOWN); // link
        press(&env, KEY_DOWN); // sub
        press(&env, KEY_A);
        assert_eq!(current(), format!("{root}/sub"));
        assert_eq!(labels(&top_menu()), [".."]);
        press(&env, KEY_A);
        assert_eq!(current(), root);

        // A on a file picks it, remembers the folder and closes
        for _ in 0..4 {
            press(&env, KEY_DOWN);
        }
        press(&env, KEY_A);
        assert_eq!(*picked2.borrow(), [format!("{root}/A.PNG")]);
        assert!(!top_is::<GuiFileBrowser>());
        assert_eq!(settings::get_string_or(LAST_FOLDER, ""), root);
        assert!(env.settings_file().contains("LastFileBrowserFolder"));
        assert!(picked.borrow().is_empty());

        // X: an empty path
        let reset = open(&root, "", FileTypes::IMAGES);
        press(&env, SDLK_x);
        assert_eq!(*reset.borrow(), [String::new()]);

        // B: closes without picking
        let none = open(&root, "", FileTypes::IMAGES);
        press(&env, KEY_B);
        assert!(!top_is::<GuiFileBrowser>());
        assert!(none.borrow().is_empty());

        // without a valid start folder: the last folder
        let _ = open("/nonexistent/folder", "", FileTypes::IMAGES);
        assert_eq!(current(), root);
        // SELECT: the screenshots folder (the home folder)
        press(&env, SDLK_SPACE);
        assert_eq!(current(), env.home.path().to_str().unwrap());
        settings::set_string_unless_default(LAST_FOLDER, "", "");
    }

    #[test]
    fn start_picks_the_selection_or_the_folder() {
        let env = Env::new();
        let dir = tree();
        let root = dir.path().to_str().unwrap().to_owned();

        // picking a folder: START on ".." picks the folder shown
        let picked = open(&root, "", FileTypes::DIRECTORY);
        press(&env, KEY_START);
        assert_eq!(*picked.borrow(), std::slice::from_ref(&root));

        // START on a subfolder picks it
        let picked = open(&root, "", FileTypes::DIRECTORY);
        press(&env, KEY_DOWN);
        press(&env, KEY_START);
        assert_eq!(*picked.borrow(), [format!("{root}/Another")]);

        // picking a file: START on a folder does nothing
        let picked = open(&root, "", FileTypes::IMAGES);
        press(&env, KEY_DOWN);
        press(&env, KEY_START);
        assert!(picked.borrow().is_empty());
        assert!(top_is::<GuiFileBrowser>());

        // left/right go to the buttons: RESET, BACK
        press(&env, KEY_RIGHT);
        let menu = top_menu();
        let buttons: Vec<String> = menu
            .borrow()
            .buttons()
            .iter()
            .map(|b| b.borrow().get_text().to_owned())
            .collect();
        assert_eq!(buttons, ["RESET", "BACK"]);
    }

    #[test]
    fn root_and_parents() {
        assert!(is_root("/") && is_root("") && !is_root("/media"));
        assert_eq!(parent_of("/media"), "/");
        assert_eq!(parent_of("/media/fat"), "/media");
        assert_eq!(file_icon(FileTypes::IMAGES, ".txt"), None);
        assert_eq!(file_icon(FileTypes::IMAGES, ".png"), Some(IMAGE_ICON));
        assert_eq!(file_icon(FileTypes::FILES, ".txt"), Some(DOCUMENT_ICON));
        assert!(FileTypes::ALL.contains(FileTypes::VIDEO));
        assert!(get_directory_files("").is_empty());
        assert!(get_directory_files("/nonexistent/folder").is_empty());
    }

    #[test]
    fn help_prompts() {
        let _env = Env::new();
        let dir = tree();
        let _ = open(dir.path().to_str().unwrap(), "", FileTypes::IMAGES);
        let top = window::peek_gui().unwrap();
        let prompts = top.borrow_mut().get_help_prompts();
        let buttons: Vec<&str> = prompts.iter().map(|(b, _)| b.as_str()).collect();
        assert_eq!(
            &buttons[buttons.len() - 5..],
            ["x", "b", "y", "select", "start"]
        );
    }
}
