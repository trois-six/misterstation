//! Menu theming of the `batocera` dialect (Batocera's
//! `ThemeData::ThemeMenu`): the `<view name="menu">` of the default theme
//! (the theme of the first system with a theme) styles ES's menus. Every
//! value defaults to ES's hard-coded menu look, so a theme without a
//! `menu` view, and every `retropie` theme, gives ES's menus.
//!
//! The menu theme is computed once per theme change ([`get_menu_theme`])
//! and costs nothing per frame. Fonts are described ([`FontSpec`]), not
//! loaded: the menu code creates them with its default sizes.

use std::cell::RefCell;
use std::rc::Rc;

use super::{ShaderSpec, ThemeData, ThemeElement};
use crate::core::math::Vec2;
use crate::core::resources::resource_manager;

/// A themed font: `fontPath` and `fontSize` when the theme sets one of
/// them (`Font::getFromTheme` with the element's default size).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontSpec {
    pub path: Option<String>,
    /// Normalized to the screen height.
    pub size: Option<f32>,
}

impl FontSpec {
    fn from_element(elem: &ThemeElement) -> Option<Self> {
        if !elem.has("fontPath") && !elem.has("fontSize") {
            return None;
        }
        Some(Self {
            path: elem
                .has("fontPath")
                .then(|| elem.get_string("fontPath").to_owned()),
            size: elem.has("fontSize").then(|| elem.get_float("fontSize")),
        })
    }
}

/// `MenuElement`: a menu text style.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuElement {
    pub color: u32,
    pub selected_color: u32,
    pub selector_color: u32,
    pub separator_color: u32,
    pub selector_gradient_color: u32,
    /// Batocera's `selectorGradientType`: false only for `horizontal`.
    pub selector_gradient_type: bool,
    /// `None`: ES's default font of this style.
    pub font: Option<FontSpec>,
}

/// `MenuBackground`.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuBackground {
    pub color: u32,
    pub center_color: u32,
    pub path: String,
    pub fade_path: String,
    pub corner_size: Vec2,
    pub scrollbar_color: u32,
    pub scrollbar_size: f32,
    pub scrollbar_corner: f32,
    pub scrollbar_alignment: String,
    /// `<fadeShader>`: applied once to the frozen screen behind menus.
    pub shader: Option<ShaderSpec>,
    /// `<menuShader>`: applied behind the menu frames.
    pub menu_shader: Option<ShaderSpec>,
}

/// The alignment of group headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAlignment {
    Left,
    Center,
    Right,
}

/// `MenuGroupElement`: group headers.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuGroupElement {
    pub color: u32,
    pub background_color: u32,
    pub separator_color: u32,
    pub line_spacing: f32,
    pub font: Option<FontSpec>,
    pub alignment: MenuAlignment,
    pub visible: bool,
}

/// `IconElement`: the menus' controls.
#[derive(Debug, Clone, PartialEq)]
pub struct IconElement {
    pub on: String,
    pub off: String,
    pub onoffauto: String,
    pub option_arrow: String,
    pub arrow: String,
    pub knob: String,
    pub textinput_ninepatch: String,
    pub textinput_ninepatch_active: String,
}

/// `ButtonElement`.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonElement {
    pub path: String,
    pub filled_path: String,
    pub corner_size: Vec2,
}

/// `GridElement`.
#[derive(Debug, Clone, PartialEq)]
pub struct GridElement {
    pub has_separator_color: bool,
    pub separator_color: u32,
}

/// `ThemeData::ThemeMenu`.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuTheme {
    pub background: MenuBackground,
    pub title: MenuElement,
    pub text: MenuElement,
    pub text_small: MenuElement,
    pub footer: MenuElement,
    pub group: MenuGroupElement,
    pub icons: IconElement,
    pub button: ButtonElement,
    pub grid: GridElement,
    /// `menuIcons` entries whose file exists (`iconSystem`...).
    menu_icons: Vec<(String, String)>,
}

impl Default for MenuTheme {
    /// ES's menu look.
    fn default() -> Self {
        let element = |color, selected, selector, separator, gradient| MenuElement {
            color,
            selected_color: selected,
            selector_color: selector,
            separator_color: separator,
            selector_gradient_color: gradient,
            selector_gradient_type: true,
            font: None,
        };
        Self {
            background: MenuBackground {
                color: 0xFFFFFFFF,
                center_color: 0xFFFFFFFF,
                path: ":/frame.png".to_owned(),
                fade_path: ":/scroll_gradient.png".to_owned(),
                corner_size: Vec2::new(16.0, 16.0),
                scrollbar_color: 0,
                scrollbar_size: 0.0025,
                scrollbar_corner: 0.01,
                scrollbar_alignment: "innerright".to_owned(),
                shader: None,
                menu_shader: None,
            },
            title: element(0x555555FF, 0x555555FF, 0x555555FF, 0xFFFFFFFF, 0x555555FF),
            text: element(0x777777FF, 0xFFFFFFFF, 0x878787FF, 0xC6C7C6FF, 0x878787FF),
            text_small: element(0x777777FF, 0xFFFFFFFF, 0x878787FF, 0xC6C7C6FF, 0x878787FF),
            footer: element(0xC6C6C6FF, 0xC6C6C6FF, 0xC6C6C6FF, 0xFFFFFFFF, 0xC6C6C6FF),
            group: MenuGroupElement {
                color: 0x777777FF,
                background_color: 0x00000010,
                separator_color: 0xC6C7C6FF,
                line_spacing: 2.0,
                font: None,
                alignment: MenuAlignment::Left,
                visible: false,
            },
            icons: IconElement {
                on: ":/on.svg".to_owned(),
                off: ":/off.svg".to_owned(),
                onoffauto: ":/auto.svg".to_owned(),
                option_arrow: ":/option_arrow.svg".to_owned(),
                arrow: ":/arrow.svg".to_owned(),
                knob: ":/slider_knob.svg".to_owned(),
                textinput_ninepatch: ":/textinput_ninepatch.png".to_owned(),
                textinput_ninepatch_active: ":/textinput_ninepatch_active.png".to_owned(),
            },
            button: ButtonElement {
                path: ":/button.png".to_owned(),
                filled_path: ":/button_filled.png".to_owned(),
                corner_size: Vec2::new(16.0, 16.0),
            },
            grid: GridElement {
                has_separator_color: false,
                separator_color: 0xC6C7C6FF,
            },
            menu_icons: Vec::new(),
        }
    }
}

fn existing(elem: &ThemeElement, prop: &str) -> Option<String> {
    if !elem.has(prop) {
        return None;
    }
    let path = elem.get_string(prop);
    resource_manager::file_exists(path).then(|| path.to_owned())
}

impl MenuTheme {
    /// `ThemeMenu(theme)`: the menu theme of `theme`'s `menu` view (ES's
    /// look for a `retropie` theme). `language` is the language setting,
    /// for the `:/auto_<language>.svg` switch icon.
    pub fn from_theme(theme: &ThemeData, language: &str) -> Self {
        let mut m = Self::default();
        if !theme.is_batocera() {
            return m;
        }

        if let Some(elem) = theme.get_element("menu", "menubg", "menuBackground") {
            let bg = &mut m.background;
            if let Some(path) = existing(elem, "path") {
                bg.path = path;
            }
            if let Some(path) = existing(elem, "fadePath") {
                bg.fade_path = path;
            }
            if elem.has("color") {
                bg.color = elem.get_uint("color");
                bg.center_color = bg.color;
            }
            if elem.has("centerColor") {
                bg.center_color = elem.get_uint("centerColor");
                if !elem.has("color") {
                    bg.color = bg.center_color;
                }
            }
            if elem.has("cornerSize") {
                bg.corner_size = elem.get_vec2("cornerSize");
            }
            if elem.has("scrollbarColor") {
                bg.scrollbar_color = elem.get_uint("scrollbarColor");
            }
            if elem.has("scrollbarSize") {
                bg.scrollbar_size = elem.get_float("scrollbarSize");
            }
            if elem.has("scrollbarCorner") {
                bg.scrollbar_corner = elem.get_float("scrollbarCorner");
            }
            if elem.has("scrollbarAlignment") {
                bg.scrollbar_alignment = elem.get_string("scrollbarAlignment").to_owned();
            }
            bg.shader = elem.shader("fadeShader");
            bg.menu_shader = elem.shader("menuShader");
        }

        if let Some(elem) = theme.get_element("menu", "menutitle", "menuText") {
            m.title.font = FontSpec::from_element(elem);
            if elem.has("color") {
                m.title.color = elem.get_uint("color");
            }
            if elem.has("selectorColor") {
                m.title.selector_color = elem.get_uint("selectorColor");
            }
        }

        if let Some(elem) = theme.get_element("menu", "menufooter", "menuText") {
            m.footer.font = FontSpec::from_element(elem);
            if elem.has("color") {
                m.footer.color = elem.get_uint("color");
            }
            if elem.has("selectorColor") {
                m.footer.selector_color = elem.get_uint("selectorColor");
            }
        }

        if let Some(elem) = theme.get_element("menu", "menugrid", "menuGrid") {
            if elem.has("separatorColor") {
                m.grid.has_separator_color = true;
                m.grid.separator_color = elem.get_uint("separatorColor");
            }
        }

        if let Some(elem) = theme.get_element("menu", "menutextsmall", "menuTextSmall") {
            m.group.visible = true;
            if let Some(font) = FontSpec::from_element(elem) {
                m.text_small.font = Some(font.clone());
                m.group.font = Some(font);
            }
            if elem.has("color") {
                m.text_small.color = elem.get_uint("color");
                m.group.color = m.text_small.color;
            }
            // Batocera also reads `selectedColor` / `selectorColor` here
            // (into the `menutext` style), but `menuTextSmall` has no such
            // properties: dead code, not ported
        }

        if let Some(elem) = theme.get_element("menu", "menutext", "menuText") {
            m.text.font = FontSpec::from_element(elem);
            if elem.has("color") {
                m.text.color = elem.get_uint("color");
            }
            if elem.has("separatorColor") {
                m.text.separator_color = elem.get_uint("separatorColor");
                m.group.separator_color = m.text.separator_color;
            }
            if elem.has("selectedColor") {
                m.text.selected_color = elem.get_uint("selectedColor");
            }
            if elem.has("selectorColor") {
                m.text.selector_color = elem.get_uint("selectorColor");
                m.text.selector_gradient_color = m.text.selector_color;
            }
            if elem.has("selectorColorEnd") {
                m.text.selector_gradient_color = elem.get_uint("selectorColorEnd");
            }
            if elem.has("selectorGradientType") {
                m.text.selector_gradient_type =
                    elem.get_string("selectorGradientType") != "horizontal";
            }
        }

        if let Some(elem) = theme.get_element("menu", "menugroup", "menuGroup") {
            m.group.visible = true;
            if let Some(font) = FontSpec::from_element(elem) {
                m.group.font = Some(font);
            }
            if elem.has("color") {
                m.group.color = elem.get_uint("color");
            }
            if elem.has("backgroundColor") {
                m.group.background_color = elem.get_uint("backgroundColor");
            }
            if elem.has("separatorColor") {
                m.group.separator_color = elem.get_uint("separatorColor");
            }
            if elem.has("lineSpacing") {
                m.group.line_spacing = elem.get_float("lineSpacing");
            }
            if elem.has("visible") {
                m.group.visible = elem.get_bool("visible");
            }
            if elem.has("alignment") {
                match elem.get_string("alignment") {
                    "left" => m.group.alignment = MenuAlignment::Left,
                    "center" => m.group.alignment = MenuAlignment::Center,
                    "right" => m.group.alignment = MenuAlignment::Right,
                    _ => {}
                }
            }
        }

        if let Some(elem) = theme.get_element("menu", "menubutton", "menuButton") {
            if elem.has("path") {
                m.button.path = elem.get_string("path").to_owned();
            }
            if elem.has("filledPath") {
                m.button.filled_path = elem.get_string("filledPath").to_owned();
            }
            if elem.has("cornerSize") {
                m.button.corner_size = elem.get_vec2("cornerSize");
            }
        }

        if let Some(elem) = theme.get_element("menu", "menutextedit", "menuTextEdit") {
            if let Some(path) = existing(elem, "active") {
                m.icons.textinput_ninepatch_active = path;
            }
            if let Some(path) = existing(elem, "inactive") {
                m.icons.textinput_ninepatch = path;
            }
        }

        if let Some(elem) = theme.get_element("menu", "menuswitch", "menuSwitch") {
            if let Some(path) = existing(elem, "pathOn") {
                m.icons.on = path;
            }
            if let Some(path) = existing(elem, "pathOff") {
                m.icons.off = path;
            }
        }

        if let Some(elem) = theme.get_element("menu", "menuslider", "menuSlider") {
            if let Some(path) = existing(elem, "path") {
                m.icons.knob = path;
            }
        }

        if let Some(elem) = theme.get_element("menu", "menuicons", "menuIcons") {
            let all = elem
                .properties()
                .map(|(n, p)| (n, &p.s))
                .chain(elem.dyn_properties().map(|(n, p)| (n, &p.s)));
            for (name, path) in all {
                if !path.is_empty() && resource_manager::file_exists(path) {
                    m.menu_icons.push((name.to_owned(), path.clone()));
                }
            }
        }

        // switch auto
        let auto_lang = format!(":/auto_{language}.svg");
        if resource_manager::file_exists(&auto_lang) {
            m.icons.onoffauto = auto_lang;
        }

        m
    }

    /// `getMenuIcon`: a `menuIcons` entry (`iconSystem`...), empty when the
    /// theme has none.
    pub fn get_menu_icon(&self, name: &str) -> &str {
        self.menu_icons
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, p)| p)
    }
}

thread_local! {
    static DEFAULT_THEME: RefCell<Option<Rc<ThemeData>>> = const { RefCell::new(None) };
    static MENU_THEME: RefCell<Option<Rc<MenuTheme>>> = const { RefCell::new(None) };
}

/// `setDefaultTheme`: the theme whose `menu`, `screen` and `splash` views
/// style the whole UI (Batocera: the last theme loaded for a real system;
/// the view controller sets it). Resets the menu theme.
pub fn set_default_theme(theme: Option<Rc<ThemeData>>) {
    DEFAULT_THEME.with(|t| *t.borrow_mut() = theme);
    MENU_THEME.with(|m| *m.borrow_mut() = None);
}

/// `getDefaultTheme`.
pub fn get_default_theme() -> Option<Rc<ThemeData>> {
    DEFAULT_THEME.with(|t| t.borrow().clone())
}

/// `getMenuTheme`: the menu theme of the default theme, built on first
/// use after each theme change.
pub fn get_menu_theme() -> Rc<MenuTheme> {
    MENU_THEME.with(|m| {
        m.borrow_mut()
            .get_or_insert_with(|| {
                let language = super::environment().language.clone();
                Rc::new(match get_default_theme() {
                    Some(theme) => MenuTheme::from_theme(&theme, &language),
                    None => MenuTheme::default(),
                })
            })
            .clone()
    })
}
