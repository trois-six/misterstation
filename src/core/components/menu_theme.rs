//! The menu look the settings-menu framework reads (Batocera's
//! `ThemeData::ThemeMenu`, the theme's `menu` view).
//!
//! Batocera builds it lazily from the current theme and resets it when the
//! theme changes; every value it does not find in the theme keeps a
//! default equal to RetroPie's hard-coded menu constants, so a theme
//! without a `menu` view (every RetroPie theme) looks like ES. Until the
//! theme engine reads the `menu` view (a later wave), only the defaults
//! are used: [`set_menu_theme`] is the hook that wave fills.
//!
//! Only the values the framework reads are here, and no font is loaded
//! until a component asks for one (`None` = ES's default font at Batocera's
//! default size), so ES's menus, which never read it, pay nothing.

use std::cell::RefCell;
use std::rc::Rc;

use crate::core::resources::font::{
    Alignment, Font, font_size_large, font_size_medium, font_size_small,
};

/// `MenuBackground`: the scrollbar part (the frame stays ES's
/// `:/frame.png`, owned by [`MenuComponent`]).
///
/// [`MenuComponent`]: super::menu_component::MenuComponent
#[derive(Debug, Clone, PartialEq)]
pub struct MenuScrollbar {
    /// `scrollbarColor`: 0 = no scrollbar (Batocera's default), 1 = "auto"
    /// (the text color at alpha 0x50).
    pub color: u32,
    /// `scrollbarSize`, a fraction of the screen width.
    pub size: f32,
    /// `scrollbarCorner`, a fraction of the bar width.
    pub corner: f32,
    /// `scrollbarAlignment`.
    pub alignment: String,
}

/// `MenuGroupElement`: group headers.
#[derive(Clone)]
pub struct MenuGroup {
    pub color: u32,
    pub background_color: u32,
    pub separator_color: u32,
    pub line_spacing: f32,
    /// `None` = `Font::get(FONT_SIZE_SMALL)`.
    pub font: Option<Rc<Font>>,
    pub alignment: Alignment,
    /// Batocera only shows group headers when the theme styles them
    /// (`menugroup` or `menutextsmall` element); `addGroup(label, true)`
    /// forces them.
    pub visible: bool,
}

/// `ThemeData::ThemeMenu`, the values the menu framework reads.
#[derive(Clone)]
pub struct MenuTheme {
    /// `Background.color` (the menu frame color).
    pub background_color: u32,
    pub scrollbar: MenuScrollbar,

    /// `Title.color`.
    pub title_color: u32,
    /// `Title.font`, `None` = `Font::get(FONT_SIZE_LARGE)`.
    pub title_font: Option<Rc<Font>>,

    /// `Text.color`.
    pub text_color: u32,
    /// `Text.selectorColor`.
    pub text_selector_color: u32,
    /// `Text.selectorGradientColor`.
    pub text_selector_gradient_color: u32,
    /// `Text.selectorGradientType`.
    pub text_selector_gradient_horizontal: bool,
    /// `Text.separatorColor`.
    pub text_separator_color: u32,
    /// `Text.font`, `None` = `Font::get(FONT_SIZE_MEDIUM)`.
    pub text_font: Option<Rc<Font>>,

    /// `TextSmall.color`.
    pub text_small_color: u32,
    /// `TextSmall.font`, `None` = `Font::get(FONT_SIZE_SMALL)`.
    pub text_small_font: Option<Rc<Font>>,

    pub group: MenuGroup,

    /// `Icons.arrow`.
    pub icon_arrow: String,
}

impl Default for MenuTheme {
    /// `ThemeMenu`'s member initializers: RetroPie's menu constants.
    fn default() -> Self {
        Self {
            background_color: 0xFFFFFFFF,
            scrollbar: MenuScrollbar {
                color: 0,
                size: 0.0025,
                corner: 0.01,
                alignment: "innerright".to_owned(),
            },
            title_color: 0x555555FF,
            title_font: None,
            text_color: 0x777777FF,
            text_selector_color: 0x878787FF,
            text_selector_gradient_color: 0x878787FF,
            text_selector_gradient_horizontal: true,
            text_separator_color: 0xC6C7C6FF,
            text_font: None,
            text_small_color: 0x777777FF,
            text_small_font: None,
            group: MenuGroup {
                color: 0x777777FF,
                background_color: 0x00000010,
                separator_color: 0xC6C7C6FF,
                line_spacing: 2.0,
                font: None,
                alignment: Alignment::Left,
                visible: false,
            },
            icon_arrow: ":/arrow.svg".to_owned(),
        }
    }
}

impl MenuTheme {
    /// `Title.font`.
    pub fn title_font(&self) -> Rc<Font> {
        self.title_font
            .clone()
            .unwrap_or_else(|| Font::get(font_size_large() as i32, Font::get_default_path()))
    }

    /// `Text.font`.
    pub fn text_font(&self) -> Rc<Font> {
        self.text_font
            .clone()
            .unwrap_or_else(|| Font::get(font_size_medium() as i32, Font::get_default_path()))
    }

    /// `TextSmall.font`.
    pub fn text_small_font(&self) -> Rc<Font> {
        self.text_small_font
            .clone()
            .unwrap_or_else(|| Font::get(font_size_small() as i32, Font::get_default_path()))
    }

    /// `Group.font`.
    pub fn group_font(&self) -> Rc<Font> {
        self.group
            .font
            .clone()
            .unwrap_or_else(|| Font::get(font_size_small() as i32, Font::get_default_path()))
    }
}

thread_local! {
    /// `ThemeData::mMenuTheme`.
    static MENU_THEME: RefCell<Option<Rc<MenuTheme>>> = const { RefCell::new(None) };
}

/// `ThemeData::getMenuTheme()`: built on first use.
pub fn menu_theme() -> Rc<MenuTheme> {
    MENU_THEME.with(|t| {
        t.borrow_mut()
            .get_or_insert_with(|| Rc::new(MenuTheme::default()))
            .clone()
    })
}

/// Replaces the menu theme (`None`: back to the defaults on next use). The
/// theme engine calls it when the default theme changes (Batocera resets
/// `mMenuTheme` there); menus already open keep the look they were built
/// with, as in Batocera.
pub fn set_menu_theme(theme: Option<MenuTheme>) {
    MENU_THEME.with(|t| *t.borrow_mut() = theme.map(Rc::new));
}

/// `Utils::HtmlColor::applyColorOpacity`: scales the alpha of `color` by
/// `opacity / 255`.
pub fn apply_color_opacity(color: u32, opacity: u8) -> u32 {
    let alpha = color & 0xFF;
    (color & 0xFFFFFF00) | ((alpha * u32::from(opacity)) / 255)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_retropie_constants() {
        set_menu_theme(None);
        let t = menu_theme();
        assert_eq!(t.text_color, 0x777777FF);
        assert_eq!(t.text_separator_color, 0xC6C7C6FF);
        assert_eq!(t.title_color, 0x555555FF);
        assert_eq!(t.scrollbar.color, 0);
        assert!(!t.group.visible);
        assert_eq!(t.icon_arrow, ":/arrow.svg");
        // shared until replaced
        assert!(Rc::ptr_eq(&t, &menu_theme()));
        set_menu_theme(Some(MenuTheme {
            text_color: 0x112233FF,
            ..MenuTheme::default()
        }));
        assert_eq!(menu_theme().text_color, 0x112233FF);
        set_menu_theme(None);
        assert_eq!(menu_theme().text_color, 0x777777FF);
    }

    #[test]
    fn color_opacity() {
        assert_eq!(apply_color_opacity(0x777777FF, 192), 0x777777C0);
        assert_eq!(apply_color_opacity(0x77777780, 192), 0x77777760);
        assert_eq!(apply_color_opacity(0x12345600, 255), 0x12345600);
    }
}
