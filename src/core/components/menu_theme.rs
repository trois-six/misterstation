//! The menu look the settings-menu framework reads (Batocera's
//! `ThemeData::ThemeMenu`, the theme's `menu` view).
//!
//! Batocera builds it lazily from the current theme and resets it when the
//! theme changes; every value it does not find in the theme keeps a
//! default equal to RetroPie's hard-coded menu constants, so a theme
//! without a `menu` view (every RetroPie theme) looks like ES.
//!
//! [`menu_theme`] bridges the parsed `menu` view
//! ([`theme_data::menu::get_menu_theme`]) to the components: the colors,
//! images and corner sizes are copied, the themed fonts are loaded once
//! (Batocera's `Font::getFromTheme`). [`MenuTheme::themed`] tells the
//! components whether the default theme is a `batocera` theme, whose menus
//! Batocera draws its own way (the selector bar in the selector colors,
//! the selected row in `selectedColor`, the buttons in the text colors,
//! the controls tinted with the text color); with a RetroPie theme it is
//! false and the components keep ES's look.
//!
//! The bridge is rebuilt only when the parsed menu theme changes (a theme
//! change). Fonts the theme does not set stay `None` until a component
//! asks for one (ES's default font at Batocera's default size), so ES's
//! menus pay one pointer comparison per lookup.
//!
//! [`theme_data::menu::get_menu_theme`]: crate::core::theme_data::menu::get_menu_theme

use std::cell::RefCell;
use std::rc::Rc;

use super::nine_patch_component::NinePatchComponent;
use super::text_component::TextComponent;
use crate::core::gui_component;
use crate::core::math::Vec2;
use crate::core::renderer;
use crate::core::resources::font::{
    Alignment, Font, font_size_large, font_size_medium, font_size_small,
};
use crate::core::theme_data::menu::{
    self as data, ButtonElement, FontSpec, IconElement, MenuAlignment,
};

/// `MenuBackground`: the scrollbar part.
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

/// `MenuBackground`: the frame of the menus and popups (its edge color is
/// [`MenuTheme::background_color`]).
#[derive(Debug, Clone, PartialEq)]
pub struct MenuFrame {
    /// `Background.path`: ES's `:/frame.png` by default.
    pub path: String,
    /// `Background.fadePath`.
    pub fade_path: String,
    /// `Background.centerColor`.
    pub center_color: u32,
    /// `Background.cornerSize`.
    pub corner_size: Vec2,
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
    /// The default theme is a `batocera` theme: the menus are drawn the
    /// way Batocera draws them (false: ES's look, every RetroPie theme).
    pub themed: bool,

    /// `Background.color` (the menu frame color).
    pub background_color: u32,
    /// `Background.path`, `fadePath`, `centerColor`, `cornerSize`.
    pub frame: MenuFrame,
    pub scrollbar: MenuScrollbar,

    /// `Title.color`.
    pub title_color: u32,
    /// `Title.selectorColor`: a background behind the title when it
    /// differs from the title's default color.
    pub title_selector_color: u32,
    /// `Title.font`, `None` = `Font::get(FONT_SIZE_LARGE)`.
    pub title_font: Option<Rc<Font>>,

    /// `Text.color`.
    pub text_color: u32,
    /// `Text.selectedColor`: the text of the selected row and button.
    pub text_selected_color: u32,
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

    /// `Footer.color`.
    pub footer_color: u32,
    /// `Footer.font`, `None` = `Font::get(FONT_SIZE_SMALL)`.
    pub footer_font: Option<Rc<Font>>,

    pub group: MenuGroup,

    /// `Icons.arrow`.
    pub icon_arrow: String,
    /// `Icons`: the switch, slider, option-list and text-input images.
    pub icons: IconElement,
    /// `Button`: the button images and corner size.
    pub button: ButtonElement,
    /// `Grid.separatorColor` when the theme sets one, else
    /// `Text.separatorColor` (Batocera's `ComponentGrid` borders).
    pub grid_separator_color: u32,
}

impl Default for MenuTheme {
    /// `ThemeMenu`'s member initializers: RetroPie's menu constants.
    fn default() -> Self {
        let data = data::MenuTheme::default();
        Self {
            themed: false,
            background_color: 0xFFFFFFFF,
            frame: MenuFrame {
                path: data.background.path,
                fade_path: data.background.fade_path,
                center_color: data.background.center_color,
                corner_size: data.background.corner_size,
            },
            scrollbar: MenuScrollbar {
                color: 0,
                size: 0.0025,
                corner: 0.01,
                alignment: "innerright".to_owned(),
            },
            title_color: 0x555555FF,
            title_selector_color: 0x555555FF,
            title_font: None,
            text_color: 0x777777FF,
            text_selected_color: 0xFFFFFFFF,
            text_selector_color: 0x878787FF,
            text_selector_gradient_color: 0x878787FF,
            text_selector_gradient_horizontal: true,
            text_separator_color: 0xC6C7C6FF,
            text_font: None,
            text_small_color: 0x777777FF,
            text_small_font: None,
            footer_color: 0xC6C6C6FF,
            footer_font: None,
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
            icons: data.icons,
            button: data.button,
            grid_separator_color: 0xC6C7C6FF,
        }
    }
}

/// `Font::getFromTheme(elem, ALL, Font::get(default_size), true)`: the
/// theme's `fontSize` (a fraction of the screen's smaller dimension) and
/// `fontPath`, each falling back to ES's default font at `default_size`,
/// the size multiplied by `MenuFontScale` (`menuScaling`, the theme
/// environment's [`menu_font_scale`]: 1 on outputs of 720 lines or more);
/// `None` when the element sets neither.
///
/// [`menu_font_scale`]: crate::core::theme_data::environment::ThemeEnvironment::menu_font_scale
fn theme_font(spec: &Option<FontSpec>, default_size: u32) -> Option<Rc<Font>> {
    let spec = spec.as_ref()?;
    let sh = renderer::get_screen_height().min(renderer::get_screen_width()) as f32;
    let size = spec
        .size
        .map(|s| (sh * s) as i32)
        .filter(|&s| s > 0)
        .unwrap_or(default_size as i32);
    let path = spec
        .path
        .clone()
        .unwrap_or_else(|| Font::get_default_path().to_owned());
    // `Font::get(size, path, menuScaling)`: `size * menuFontScale()`
    let scale = crate::core::theme_data::environment().menu_font_scale;
    let size = if scale > 0.0 && scale != 1.0 {
        (size as f32 * scale) as i32
    } else {
        size
    };
    Some(Font::get_unscaled(size, &path))
}

impl MenuTheme {
    /// The menu look of a parsed menu theme (`ThemeMenu(theme)`), the
    /// themed fonts loaded. `batocera`: the default theme is a `batocera`
    /// theme, drawn Batocera's way.
    pub fn from_data(m: &data::MenuTheme, batocera: bool) -> Self {
        let bg = &m.background;
        let group_alignment = match m.group.alignment {
            MenuAlignment::Left => Alignment::Left,
            MenuAlignment::Center => Alignment::Center,
            MenuAlignment::Right => Alignment::Right,
        };
        Self {
            themed: batocera,
            background_color: bg.color,
            frame: MenuFrame {
                path: bg.path.clone(),
                fade_path: bg.fade_path.clone(),
                center_color: bg.center_color,
                corner_size: bg.corner_size,
            },
            scrollbar: MenuScrollbar {
                color: bg.scrollbar_color,
                size: bg.scrollbar_size,
                corner: bg.scrollbar_corner,
                alignment: bg.scrollbar_alignment.clone(),
            },
            title_color: m.title.color,
            title_selector_color: m.title.selector_color,
            title_font: theme_font(&m.title.font, font_size_large()),
            text_color: m.text.color,
            text_selected_color: m.text.selected_color,
            text_selector_color: m.text.selector_color,
            text_selector_gradient_color: m.text.selector_gradient_color,
            text_selector_gradient_horizontal: m.text.selector_gradient_type,
            text_separator_color: m.text.separator_color,
            text_font: theme_font(&m.text.font, font_size_medium()),
            text_small_color: m.text_small.color,
            text_small_font: theme_font(&m.text_small.font, font_size_small()),
            footer_color: m.footer.color,
            footer_font: theme_font(&m.footer.font, font_size_small()),
            group: MenuGroup {
                color: m.group.color,
                background_color: m.group.background_color,
                separator_color: m.group.separator_color,
                line_spacing: m.group.line_spacing,
                font: theme_font(&m.group.font, font_size_small()),
                alignment: group_alignment,
                visible: m.group.visible,
            },
            icon_arrow: m.icons.arrow.clone(),
            icons: m.icons.clone(),
            button: m.button.clone(),
            grid_separator_color: if m.grid.has_separator_color {
                m.grid.separator_color
            } else {
                m.text.separator_color
            },
        }
    }

    /// Gives a frame its menu look (Batocera's menus and popups:
    /// `setImagePath(Background.path)`, `setEdgeColor(Background.color)`,
    /// `setCenterColor(Background.centerColor)`,
    /// `setCornerSize(Background.cornerSize)`). By default ES's
    /// `:/frame.png`, white, 16 px corners: what ES's frames have.
    ///
    /// Only what differs from the frame's current look is set (each setter
    /// rebuilds the vertices).
    pub fn apply_frame(&self, frame: &mut NinePatchComponent) {
        if frame.get_image_path() != self.frame.path {
            frame.set_image_path(&self.frame.path);
        }
        if frame.get_edge_color() != self.background_color {
            frame.set_edge_color(self.background_color);
        }
        if frame.get_center_color() != self.frame.center_color {
            frame.set_center_color(self.frame.center_color);
        }
        let corner = Vec2::new(
            self.frame.corner_size.x.trunc(),
            self.frame.corner_size.y.trunc(),
        );
        if frame.get_corner_size() != corner {
            frame.set_corner_size_v(corner);
        }
    }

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

    /// `Footer.font`.
    pub fn footer_font(&self) -> Rc<Font> {
        self.footer_font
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

/// Where the current menu theme comes from.
enum Source {
    /// Set by [`set_menu_theme`].
    Set(Rc<MenuTheme>),
    /// Bridged from the parsed menu theme `from`.
    Bridged {
        from: Rc<data::MenuTheme>,
        theme: Rc<MenuTheme>,
    },
}

thread_local! {
    /// `ThemeData::mMenuTheme`.
    static MENU_THEME: RefCell<Option<Source>> = const { RefCell::new(None) };
}

/// `ThemeData::getMenuTheme()`: the menu look of the default theme, built
/// on first use after each theme change (when the parsed menu theme it
/// was built from is replaced).
pub fn menu_theme() -> Rc<MenuTheme> {
    if let Some(theme) = MENU_THEME.with(|t| match &*t.borrow() {
        Some(Source::Set(theme)) => Some(theme.clone()),
        _ => None,
    }) {
        return theme;
    }
    let from = data::get_menu_theme();
    if let Some(theme) = MENU_THEME.with(|t| match &*t.borrow() {
        Some(Source::Bridged { from: f, theme }) if Rc::ptr_eq(f, &from) => Some(theme.clone()),
        _ => None,
    }) {
        return theme;
    }
    let batocera = data::get_default_theme().is_some_and(|t| t.is_batocera());
    let theme = Rc::new(if batocera {
        MenuTheme::from_data(&from, true)
    } else {
        // a RetroPie theme parses to the defaults: ES's look
        MenuTheme::default()
    });
    MENU_THEME.with(|t| {
        *t.borrow_mut() = Some(Source::Bridged {
            from,
            theme: theme.clone(),
        });
    });
    theme
}

/// Replaces the menu theme (`None`: the default theme's again on next
/// use). Menus already open keep the look they were built with, as in
/// Batocera.
pub fn set_menu_theme(theme: Option<MenuTheme>) {
    MENU_THEME.with(|t| *t.borrow_mut() = theme.map(|t| Source::Set(Rc::new(t))));
}

/// Batocera's `Renderer::ScreenSettings::fullScreenMenus()`: the
/// `FullScreenMenu` setting when set (`true` / anything else), else a
/// small output (`isSmallScreen`: the theme environment's `small_screen`,
/// decided on the output resolution, 480 pixels or less in either
/// direction, or `ForceSmallScreen`).
pub fn screen_full_screen_menus() -> bool {
    full_screen_menu_setting()
        .unwrap_or_else(|| crate::core::theme_data::environment().small_screen)
}

/// The `FullScreenMenu` setting, `None` while unset.
fn full_screen_menu_setting() -> Option<bool> {
    crate::core::settings::with_string("FullScreenMenu", |v| match v {
        Some(v) if !v.is_empty() => Some(v == "true"),
        _ => None,
    })
}

/// Whether the menus fill the screen: the `FullScreenMenu` setting when
/// set; else, with a `batocera` menu theme, Batocera's small-screen rule
/// ([`screen_full_screen_menus`]). Unset with a RetroPie theme: never
/// (ES's menu sizes).
pub fn full_screen_menus() -> bool {
    full_screen_menu_setting().unwrap_or_else(|| {
        menu_theme().themed && crate::core::theme_data::environment().small_screen
    })
}

/// Whether the menus open with Batocera's animations (`animateTo`: the
/// main menu, the game list and game options and the quick access
/// menu): see [`batocera_menu_behaviors`]. `animateTo` itself checks
/// `TransitionStyle` and `PowerSaverMode` ([`animate_to_enabled`]).
///
/// [`animate_to_enabled`]: crate::core::gui_component::animate_to_enabled
pub fn animate_menus() -> bool {
    batocera_menu_behaviors()
}

/// Whether ES's menus take Batocera's behaviors (its opening animations
/// and the game menu's side panel, the blinking text cursor, RESET in the
/// text-edit popup, the wider slider on small outputs): with a `batocera`
/// menu theme, and on a Batocera installation with every theme, as
/// Batocera does (owner's decision). Elsewhere RetroPie themes keep ES's
/// menus.
pub fn batocera_menu_behaviors() -> bool {
    menu_theme().themed || crate::core::installation::is_batocera()
}

/// `Font::get(FONT_SIZE_MEDIUM)` of ES's menus: the menu theme's
/// `Text.font` (the same font by default).
pub fn font_medium() -> Rc<Font> {
    menu_theme().text_font()
}

/// `std::make_shared<TextComponent>(window, text, Font::get(FONT_SIZE_MEDIUM),
/// 0x777777FF)` of ES's menus: `text` in the menu theme's `Text` font and
/// color (ES's by default).
pub fn menu_text(text: &str, alignment: Alignment) -> Rc<RefCell<TextComponent>> {
    let theme = menu_theme();
    gui_component::make(TextComponent::with_text(
        text,
        theme.text_font(),
        theme.text_color,
        alignment,
    ))
}

/// The same with `FONT_SIZE_SMALL`: the menu theme's `TextSmall` font and
/// color.
pub fn menu_small_text(text: &str, alignment: Alignment) -> Rc<RefCell<TextComponent>> {
    let theme = menu_theme();
    gui_component::make(TextComponent::with_text(
        text,
        theme.text_small_font(),
        theme.text_small_color,
        alignment,
    ))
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
        let _lock = crate::core::test_lock::lock();
        set_menu_theme(None);
        let t = menu_theme();
        assert!(!t.themed);
        assert_eq!(t.text_color, 0x777777FF);
        assert_eq!(t.text_separator_color, 0xC6C7C6FF);
        assert_eq!(t.title_color, 0x555555FF);
        assert_eq!(t.scrollbar.color, 0);
        assert!(!t.group.visible);
        assert_eq!(t.icon_arrow, ":/arrow.svg");
        assert_eq!(t.frame.path, ":/frame.png");
        assert_eq!(t.frame.corner_size, Vec2::new(16.0, 16.0));
        assert_eq!(t.button.path, ":/button.png");
        assert_eq!(t.icons.on, ":/on.svg");
        assert_eq!(t.grid_separator_color, 0xC6C7C6FF);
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
    fn the_parsed_values_reach_the_bridge() {
        let _lock = crate::core::test_lock::lock();
        super::super::test_util::screen();
        let mut m = data::MenuTheme::default();
        m.background.color = 0x242424D0;
        m.background.center_color = 0x242424D0;
        m.background.path = "/carbon/art/frame.png".to_owned();
        m.background.corner_size = Vec2::new(32.0, 32.0);
        m.background.scrollbar_color = 0x96969620;
        m.title.color = 0xFAFAFAFF;
        m.title.font = Some(FontSpec {
            path: None,
            size: Some(0.05),
        });
        m.text.color = 0x969696FF;
        m.text.selected_color = 0xFFFFFFFF;
        m.text.selector_color = 0x2B5DAAFF;
        m.text.selector_gradient_color = 0x1E3E6EFF;
        m.text.selector_gradient_type = false;
        m.text.separator_color = 0x00000000;
        m.footer.color = 0x777777FF;
        m.button.corner_size = Vec2::new(8.0, 8.0);
        m.grid.has_separator_color = true;
        m.grid.separator_color = 0xFFFFFF08;
        m.group.alignment = MenuAlignment::Center;

        let t = MenuTheme::from_data(&m, true);
        assert!(t.themed);
        assert_eq!(t.background_color, 0x242424D0);
        assert_eq!(t.frame.path, "/carbon/art/frame.png");
        assert_eq!(t.frame.corner_size, Vec2::new(32.0, 32.0));
        assert_eq!(t.scrollbar.color, 0x96969620);
        assert_eq!(t.title_color, 0xFAFAFAFF);
        // 5 % of the 720-pixel test screen, ES's default font file
        let title = t.title_font();
        assert_eq!(title.get_size(), 36);
        assert_eq!(title.get_path(), Font::get_default_path());
        // the styles the theme leaves alone keep ES's default fonts
        assert!(t.text_font.is_none());
        assert_eq!(t.text_color, 0x969696FF);
        assert_eq!(t.text_selected_color, 0xFFFFFFFF);
        assert_eq!(t.text_selector_color, 0x2B5DAAFF);
        assert_eq!(t.text_selector_gradient_color, 0x1E3E6EFF);
        assert!(!t.text_selector_gradient_horizontal);
        assert_eq!(t.text_separator_color, 0);
        assert_eq!(t.footer_color, 0x777777FF);
        assert_eq!(t.button.corner_size, Vec2::new(8.0, 8.0));
        assert_eq!(t.grid_separator_color, 0xFFFFFF08);
        assert_eq!(t.group.alignment, Alignment::Center);

        // the frame
        let mut frame = NinePatchComponent::new("");
        t.apply_frame(&mut frame);
        assert_eq!(frame.get_corner_size(), Vec2::new(32.0, 32.0));
    }

    #[test]
    fn menu_font_scale_enlarges_the_theme_fonts_only() {
        use crate::core::theme_data::environment::{self as env, ThemeEnvironment};
        let _lock = crate::core::test_lock::lock();
        super::super::test_util::screen();
        let mut m = data::MenuTheme::default();
        m.title.font = Some(FontSpec {
            path: None,
            size: Some(0.05),
        });
        m.footer.font = Some(FontSpec {
            path: Some(Font::get_default_path().to_owned()),
            size: None,
        });

        // a small output (MiSTer's surface shown at 480 lines): 1.31
        env::set_environment(ThemeEnvironment {
            menu_font_scale: 1.31,
            ..ThemeEnvironment::default()
        });
        let t = MenuTheme::from_data(&m, true);
        // 36 px (5 % of 720) times 1.31
        assert_eq!(t.title_font().get_size(), 47);
        // no size: ES's small size, scaled
        assert_eq!(
            t.footer_font().get_size(),
            (font_size_small() as f32 * 1.31) as i32
        );
        // the fonts the theme does not set keep ES's sizes
        assert_eq!(t.text_font().get_size(), font_size_medium() as i32);

        // 720 lines or more: unchanged
        env::set_environment(ThemeEnvironment::default());
        let t = MenuTheme::from_data(&m, true);
        assert_eq!(t.title_font().get_size(), 36);
    }

    #[test]
    fn a_retropie_theme_keeps_es_look() {
        let _lock = crate::core::test_lock::lock();
        // no default theme, or a RetroPie one: the defaults
        crate::core::theme_data::menu::set_default_theme(Some(Rc::new(
            crate::core::theme_data::ThemeData::new(),
        )));
        set_menu_theme(None);
        let t = menu_theme();
        assert!(!t.themed);
        assert_eq!(t.frame, MenuTheme::default().frame);
        assert_eq!(t.text_color, 0x777777FF);
        // rebuilt only when the parsed theme changes
        assert!(Rc::ptr_eq(&t, &menu_theme()));
        crate::core::theme_data::menu::set_default_theme(None);
        assert!(!Rc::ptr_eq(&t, &menu_theme()));
        set_menu_theme(None);
    }

    #[test]
    fn a_batocera_theme_menu_view_reaches_the_components() {
        use crate::core::theme_data::ThemeData;
        use crate::core::theme_data::environment::DialectSetting;
        let _lock = crate::core::test_lock::lock();
        super::super::test_util::screen();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("theme.xml");
        std::fs::write(
            &path,
            r#"<theme><formatVersion>7</formatVersion><view name="menu">
            <menuBackground name="menubg"><color>242424</color><cornerSize>32 32</cornerSize></menuBackground>
            <menuText name="menutitle"><color>FAFAFA</color></menuText>
            <menuText name="menutext"><color>969696</color><selectedColor>FFFFFF</selectedColor>
              <selectorColor>2B5DAA</selectorColor><separatorColor>00000000</separatorColor></menuText>
            <menuButton name="menubutton"><cornerSize>8 8</cornerSize></menuButton>
            </view></theme>"#,
        )
        .unwrap();
        let sys = std::collections::BTreeMap::from([
            ("system.name".to_owned(), "snes".to_owned()),
            ("system.theme".to_owned(), "snes".to_owned()),
        ]);
        let mut theme = ThemeData::new();
        theme
            .load_file_with(&sys, path.to_str().unwrap(), DialectSetting::Batocera)
            .unwrap_or_else(|e| panic!("{}", e.what()));
        crate::core::theme_data::menu::set_default_theme(Some(Rc::new(theme)));
        set_menu_theme(None);

        let t = menu_theme();
        assert!(t.themed);
        assert_eq!(t.background_color, 0x242424FF);
        assert_eq!(t.frame.center_color, 0x242424FF);
        assert_eq!(t.frame.corner_size, Vec2::new(32.0, 32.0));
        // no themed frame image: ES's
        assert_eq!(t.frame.path, ":/frame.png");
        assert_eq!(t.title_color, 0xFAFAFAFF);
        assert_eq!(t.text_color, 0x969696FF);
        assert_eq!(t.text_selected_color, 0xFFFFFFFF);
        assert_eq!(t.text_selector_color, 0x2B5DAAFF);
        assert_eq!(t.text_selector_gradient_color, 0x2B5DAAFF);
        assert_eq!(t.text_separator_color, 0);
        assert_eq!(t.grid_separator_color, 0);
        assert_eq!(t.button.corner_size, Vec2::new(8.0, 8.0));

        crate::core::theme_data::menu::set_default_theme(None);
        assert!(!menu_theme().themed);
        // Batocera's menu behaviors: a batocera theme, or any theme on a
        // Batocera installation
        assert!(!batocera_menu_behaviors() && !animate_menus());
        crate::core::installation::set_batocera_for_test(true);
        assert!(batocera_menu_behaviors() && animate_menus());
        assert!(!menu_theme().themed, "the menus keep ES's look");
        crate::core::installation::set_batocera_for_test(false);
        set_menu_theme(None);
    }

    #[test]
    fn color_opacity() {
        assert_eq!(apply_color_opacity(0x777777FF, 192), 0x777777C0);
        assert_eq!(apply_color_opacity(0x77777780, 192), 0x77777760);
        assert_eq!(apply_color_opacity(0x12345600, 255), 0x12345600);
    }
}
