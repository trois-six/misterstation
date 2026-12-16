//! Port of `es-core/src/components/HelpComponent.{h,cpp}`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::component_grid::ComponentGrid;
use super::image_component::ImageComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::locale::{self, tr};
use crate::core::math::{self, Transform, Vec2i, Vec3};
use crate::core::resources::font::Alignment;
use crate::core::resources::resource_manager;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::settings;
use crate::core::utils::string_util;

#[allow(dead_code)]
const OFFSET_X: i32 = 12; // move the entire thing right by this amount (px)
#[allow(dead_code)]
const OFFSET_Y: i32 = 12; // move the entire thing up by this amount (px)

const ICON_TEXT_SPACING: f32 = 8.0; // space between [icon] and [text] (px)
const ENTRY_SPACING: f32 = 16.0; // space between [text] and next [icon] (px)

/// `ICON_PATH_MAP`.
const ICON_PATH_MAP: &[(&str, &str)] = &[
    ("up/down", ":/help/dpad_updown.svg"),
    ("left/right", ":/help/dpad_leftright.svg"),
    ("up/down/left/right", ":/help/dpad_all.svg"),
    ("a", ":/help/button_a.svg"),
    ("b", ":/help/button_b.svg"),
    ("x", ":/help/button_x.svg"),
    ("y", ":/help/button_y.svg"),
    ("l", ":/help/button_l.svg"),
    ("r", ":/help/button_r.svg"),
    ("lr", ":/help/button_lr.svg"),
    ("start", ":/help/button_start.svg"),
    ("select", ":/help/button_select.svg"),
    // Batocera: the file manager's key (a Batocera installation, whose
    // resources have the image)
    ("F1", ":/help/F1.svg"),
];

/// `class HelpComponent`.
pub struct HelpComponent {
    base: GuiComponentBase,
    icon_cache: BTreeMap<String, Rc<TextureResource>>,
    grid: Option<Rc<RefCell<ComponentGrid>>>,
    prompts: Vec<HelpPrompt>,
    style: HelpStyle,
    /// Batocera's `mHotItem` (I8): the prompt under the mouse, -1 for none.
    hot_item: i32,
    /// What the grid was last laid out from by [`show`](Self::show) (the
    /// `ShowHelpPrompts` setting, the language and its direction, the X/Y
    /// swap), `None`
    /// once anything else changed it.
    shown: Option<(bool, Option<&'static str>, bool, bool)>,
}

impl Default for HelpComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl HelpComponent {
    /// `HelpComponent(window)`.
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            icon_cache: BTreeMap::new(),
            grid: None,
            prompts: Vec::new(),
            style: HelpStyle::new(),
            hot_item: -1,
            shown: None,
        }
    }

    /// `clearPrompts`, `setStyle` and `setPrompts`, as `Window::setHelpPrompts`
    /// calls them.
    ///
    /// Not in ES (performance): a bar that would be laid out as the one
    /// shown (the same prompts, an equal style, the same setting and
    /// language) is kept. ES lays it out anew, a new image and text per
    /// prompt, at every move of a list or of the carousel (a carousel step
    /// on the DE10-Nano: 12 to 30 ms and some 3,700 allocations), into the
    /// same picture.
    pub fn show(&mut self, prompts: &[HelpPrompt], style: &HelpStyle) {
        let key = (
            settings::get_bool("ShowHelpPrompts"),
            locale::current_language(),
            locale::is_rtl(),
            settings::get_bool(crate::core::input_config::INVERT_XY_BUTTONS),
        );
        if self.shown == Some(key) && self.prompts == prompts && self.style.same(style) {
            return;
        }
        self.clear_prompts();
        self.set_style(style);
        self.set_prompts(prompts);
        self.shown = Some(key);
    }

    /// `clearPrompts`.
    pub fn clear_prompts(&mut self) {
        self.prompts.clear();
        self.update_grid();
    }

    /// `setPrompts`.
    pub fn set_prompts(&mut self, prompts: &[HelpPrompt]) {
        self.prompts = prompts.to_vec();
        self.update_grid();
    }

    /// `setStyle`.
    pub fn set_style(&mut self, style: &HelpStyle) {
        // Batocera: another theme's icons are looked up again
        if self.style.icon_map != style.icon_map {
            self.icon_cache.clear();
        }
        self.style = style.clone();
        self.update_grid();
    }

    /// The prompts shown.
    #[cfg(test)]
    pub fn prompts(&self) -> &[HelpPrompt] {
        &self.prompts
    }

    /// `mGrid`.
    #[cfg(test)]
    pub fn grid(&self) -> Option<&Rc<RefCell<ComponentGrid>>> {
        self.grid.as_ref()
    }

    /// `updateGrid`.
    fn update_grid(&mut self) {
        self.shown = None;
        if !settings::get_bool("ShowHelpPrompts") || self.prompts.is_empty() {
            self.grid = None;
            return;
        }

        // ES dereferences a null font here (FONT_SIZE_SMALL == 0); no grid
        // instead.
        let Some(font) = self.style.font.clone() else {
            log::error!("HelpComponent: no help font");
            self.grid = None;
            return;
        };

        let mut grid = ComponentGrid::new(Vec2i::new(self.prompts.len() as i32 * 4, 1));
        // [icon] [spacer1] [text] [spacer2]

        let mut icons = Vec::with_capacity(self.prompts.len());
        let mut labels = Vec::with_capacity(self.prompts.len());

        let mut width = 0.0;
        let height = math::round(font.get_letter_height() * 1.25);
        let prompts = std::mem::take(&mut self.prompts);
        for (button, action) in &prompts {
            let icon = gui_component::make(ImageComponent::new());
            {
                // Degauss's X/Y swap: the X and Y prompts show the button
                // that now answers them
                let texture =
                    self.get_icon_texture(crate::core::input_config::help_icon_name(button));
                let mut icon = icon.borrow_mut();
                // Batocera's help icons are linear textures (filtered with
                // its rendering only)
                icon.set_is_linear(true);
                icon.set_image_texture(texture);
                icon.set_color_shift(self.style.icon_color);
                icon.set_resize(0.0, height);
            }

            // Batocera (T2): the prompts are translated (ES's actions are
            // the catalog keys)
            let lbl = gui_component::make(TextComponent::with_text(
                &string_util::to_upper(tr(action)),
                font.clone(),
                self.style.text_color,
                Alignment::Left,
            ));
            // Batocera: a theme's glow around the labels
            if self.style.glow_size != 0 {
                lbl.borrow_mut().set_glow(
                    self.style.glow_color,
                    self.style.glow_size,
                    self.style.glow_offset,
                );
            }

            width += icon.borrow().get_size().x
                + lbl.borrow().get_size().x
                + ICON_TEXT_SPACING
                + ENTRY_SPACING;

            icons.push(icon);
            labels.push(lbl);
        }
        self.prompts = prompts;

        grid.set_size(width, height);
        let rtl = locale::is_rtl();
        let mut items: Vec<_> = icons.into_iter().zip(labels).collect();
        if rtl {
            // Batocera (T3): the prompts from right to left, each label
            // before its icon
            items.reverse();
        }
        for (i, (icon, label)) in items.into_iter().enumerate() {
            let col = i as i32 * 4;
            let icon_width = icon.borrow().get_size().x;
            let label_width = label.borrow().get_size().x;
            if rtl {
                grid.set_col_width_perc(col, label_width / width, true);
                grid.set_col_width_perc(col + 1, ENTRY_SPACING / width, true);
                grid.set_col_width_perc(col + 2, icon_width / width, true);
                grid.set_col_width_perc(col + 3, ICON_TEXT_SPACING / width, true);
                grid.set_entry(label, Vec2i::new(col, 0), false, false);
                grid.set_entry(icon, Vec2i::new(col + 2, 0), false, false);
                continue;
            }
            grid.set_col_width_perc(col, icon_width / width, true);
            grid.set_col_width_perc(col + 1, ICON_TEXT_SPACING / width, true);
            grid.set_col_width_perc(col + 2, label_width / width, true);

            grid.set_entry(icon, Vec2i::new(col, 0), false, false);
            grid.set_entry(label, Vec2i::new(col + 2, 0), false, false);
        }

        grid.set_position_v(Vec3::new(self.style.position.x, self.style.position.y, 0.0));
        //mGrid->setPosition(OFFSET_X, Renderer::getScreenHeight() - mGrid->getSize().y() - OFFSET_Y);
        grid.set_origin_v(self.style.origin);

        self.grid = Some(gui_component::make(grid));
    }

    /// `getIconTexture`.
    fn get_icon_texture(&mut self, name: &str) -> Option<Rc<TextureResource>> {
        if let Some(tex) = self.icon_cache.get(name) {
            return Some(tex.clone());
        }

        // Batocera: the theme's image of the button first (carbon's
        // `buttons_east.svg`... where ES draws its A, B, X and Y letters)
        if let Some((_, path)) = self.style.icon_map.iter().find(|(b, _)| *b == name)
            && resource_manager::file_exists(path)
        {
            let tex = TextureResource::get(path, false, false, true, true);
            self.icon_cache.insert(name.to_owned(), tex.clone());
            return Some(tex);
        }

        let Some(&(_, path)) = ICON_PATH_MAP.iter().find(|(n, _)| *n == name) else {
            log::error!("Unknown help icon \"{name}\"!");
            return None;
        };
        if !resource_manager::file_exists(path) {
            log::error!("Help icon \"{name}\" - corresponding image file \"{path}\" misisng!");
            return None;
        }

        let tex = TextureResource::get(path, false, false, true, true);
        self.icon_cache.insert(name.to_owned(), tex.clone());
        Some(tex)
    }
}

impl GuiComponent for HelpComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn set_opacity(&mut self, opacity: u8) {
        // GuiComponent::setOpacity
        self.base.opacity = opacity;
        self.base.set_children_opacity(opacity);

        // ES dereferences a null mGrid when there are no prompts.
        if let Some(grid) = &self.grid {
            let grid = grid.borrow();
            for i in 0..grid.base().get_child_count() {
                grid.base().get_child(i).borrow_mut().set_opacity(opacity);
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();

        if let Some(grid) = &self.grid {
            let mut grid = grid.borrow_mut();
            // Batocera's Ctrl-M view (I15): the prompt under the pointer
            if self.hot_item >= 0 && crate::core::mouse::debug_mouse() {
                let grid_trans = trans * grid.get_transform();
                let height = crate::core::mouse::layout_rect(&grid_trans, grid.get_size()).h;
                crate::core::renderer::set_matrix(&grid_trans);
                let mut gx = 0.0;
                let mut i = 0;
                while i < grid.grid_size().x {
                    let width = grid.get_col_width(i)
                        + grid.get_col_width(i + 1)
                        + grid.get_col_width(i + 2);
                    let spacing = grid.get_col_width(i + 3);
                    if self.hot_item == i / 4 {
                        crate::core::renderer::draw_rect(
                            gx - spacing / 2.0,
                            0.0,
                            width + spacing / 2.0,
                            height as f32,
                            0xFFFF_FF10,
                            0xFFFF_FF10,
                        );
                        break;
                    }
                    gx += width + spacing;
                    i += 4;
                }
            }
            grid.render(&trans);
        }
    }

    /// Batocera's `HelpComponent::hitTest` (I8): the bar (down to the
    /// screen's bottom when its font is taller than what is left, from
    /// the left edge when it starts within 20 pixels of it), and the
    /// prompt under the pointer (`mHotItem`).
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        use crate::core::mouse::screen_rect;
        let old_hot = std::mem::replace(&mut self.hot_item, -1);
        let Some(grid) = self.grid.clone() else {
            self.base.mouse_over = false;
            return false;
        };
        let mut grid = grid.borrow_mut();
        let mut trans = *parent_trans * self.get_transform() * grid.get_transform();
        let mut rect = screen_rect(&trans, grid.get_size());
        let screen_h = crate::core::renderer::get_screen_height();
        if let Some(font) = &self.style.font
            && font.get_height(1.5) > screen_h as f32 - grid.get_position().y
        {
            rect.h = screen_h - rect.y;
        }
        if rect.x < 20 {
            rect.w += rect.x;
            rect.x = 0;
        }
        let hit = rect.contains(x, y);
        self.base.mouse_over = hit;
        if hit {
            hits.push_self();
        }
        let columns = grid.grid_size().x;
        let mut i = 0;
        while i < columns {
            let width: f32 = (i..i + 4).map(|c| grid.get_col_width(c)).sum();
            let item = screen_rect(&trans, crate::core::math::Vec2::new(width, rect.h as f32));
            if item.contains(x, y) {
                self.hot_item = i / 4;
                break;
            }
            trans.translate(crate::core::math::Vec3::new(width, 0.0, 0.0));
            i += 4;
        }
        // (the Ctrl-M view marks the prompt under the pointer)
        if self.hot_item != old_hot && crate::core::mouse::debug_mouse() {
            hits.set_changed();
        }
        hit
    }

    /// Batocera's `HelpComponent::onMouseClick`: a press on a prompt runs
    /// the action the top GUI attaches to it (`HelpPrompt::action`).
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        if button == 1
            && pressed
            && let Some((prompt, _)) = usize::try_from(self.hot_item)
                .ok()
                .and_then(|i| self.prompts.get(i))
        {
            let prompt = prompt.clone();
            // (after this event: the top GUI may be handling it)
            crate::core::window::defer(move || {
                if let Some(top) = crate::core::window::peek_gui() {
                    top.borrow_mut().help_prompt_action(&prompt);
                }
            });
            return Some(true);
        }
        // Owner's decision (2026-11-27), a deviation from Batocera: in a
        // menu a gun's shot on the bar but on no prompt is no element's
        // (see `mouse::gun_menu_shot`)
        if button == 1 && crate::core::mouse::gun_menu_shot() {
            return Some(false);
        }
        Some(button == 1 && self.base.mouse_over)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::math::Vec2;

    fn p(a: &str, b: &str) -> HelpPrompt {
        (a.to_owned(), b.to_owned())
    }

    #[test]
    fn the_same_bar_is_kept() {
        let _lock = test_util::settings_lock();
        let mut help = HelpComponent::new();
        let mut style = HelpStyle::new();
        style.font = Some(crate::core::resources::font::Font::get(
            25,
            crate::core::resources::font::FONT_PATH_REGULAR,
        ));
        let prompts = [p("left/right", "choose"), p("a", "select")];
        help.show(&prompts, &style);
        let first = help.grid().unwrap().clone();
        // the same prompts and an equal style (another object): kept
        help.show(&prompts, &style.clone());
        assert!(Rc::ptr_eq(&first, help.grid().unwrap()));
        // other prompts, another color, the setting: laid out anew
        help.show(&prompts[..1], &style);
        assert_eq!(help.prompts(), &prompts[..1]);
        let second = help.grid().unwrap().clone();
        assert!(!Rc::ptr_eq(&first, &second));
        style.text_color = 0xFF00_00FF;
        help.show(&prompts[..1], &style);
        assert!(!Rc::ptr_eq(&second, help.grid().unwrap()));
        settings::set_bool("ShowHelpPrompts", false);
        help.show(&prompts[..1], &style);
        assert!(help.grid().is_none());
        settings::set_bool("ShowHelpPrompts", true);
        help.show(&prompts[..1], &style);
        assert!(help.grid().is_some());
        // a direct change of ES's calls: laid out anew by the next one
        let third = help.grid().unwrap().clone();
        help.clear_prompts();
        help.show(&prompts[..1], &style);
        assert!(!Rc::ptr_eq(&third, help.grid().unwrap()));
    }

    #[test]
    fn grid_columns_follow_es_layout() {
        let _lock = test_util::settings_lock();
        let mut help = HelpComponent::new();
        let mut style = HelpStyle::new();
        style.font = Some(crate::core::resources::font::Font::get(
            25,
            crate::core::resources::font::FONT_PATH_REGULAR,
        ));
        style.position = Vec2::new(10.0, 600.0);
        style.origin = Vec2::new(0.0, 0.5);
        help.set_style(&style);
        assert!(help.grid().is_none());

        help.set_prompts(&[p("a", "launch"), p("b", "back")]);
        let grid = help.grid().unwrap().clone();
        let grid = grid.borrow();
        assert_eq!(grid.grid_size(), Vec2i::new(8, 1));
        assert_eq!(grid.base().get_child_count(), 4);

        let font = style.font.clone().unwrap();
        let height = math::round(font.get_letter_height() * 1.25);
        assert_eq!(grid.get_size().y, height);

        let size = |i: usize| grid.base().get_child(i).borrow().get_size();
        let pos = |i: usize| grid.base().get_child(i).borrow().get_position();
        // icon: square svg resized to the row height
        assert_eq!(size(0).y, height);
        // label: one line of the help font
        assert_eq!(size(1), font.size_text("LAUNCH", 1.5));
        let width = size(0).x + size(1).x + size(2).x + size(3).x + 2.0 * (8.0 + 16.0);
        assert!((grid.get_size().x - width).abs() < 1e-3);

        // [icon][8][text][16][icon][8][text][16], each centered in its cell
        assert!((pos(0).x - 0.0).abs() < 1e-3);
        assert!((pos(1).x - (size(0).x + 8.0)).abs() < 1e-3);
        assert!((pos(2).x - (size(0).x + 8.0 + size(1).x + 16.0)).abs() < 1e-3);
        assert!((pos(1).y - (height - size(1).y) / 2.0).abs() < 1e-3);

        assert_eq!(grid.get_position(), Vec3::new(10.0, 600.0, 0.0));
        assert_eq!(grid.get_origin(), Vec2::new(0.0, 0.5));
    }

    #[test]
    fn icons_are_cached_and_unknown_icons_have_no_texture() {
        let _lock = test_util::settings_lock();
        let mut help = HelpComponent::new();
        let a1 = help.get_icon_texture("a").unwrap();
        let a2 = help.get_icon_texture("a").unwrap();
        assert!(Rc::ptr_eq(&a1, &a2));
        assert!(help.get_icon_texture("hotkey").is_none());

        help.set_prompts(&[p("hotkey", "x")]);
        let grid = help.grid().unwrap().clone();
        let icon_size = grid.borrow().base().get_child(0).borrow().get_size();
        assert_eq!(icon_size, Vec2::ZERO);
    }

    /// Carbon's help icons: a batocera theme's `iconA`... replace the
    /// bundled letters; a theme without them (or a RetroPie theme) keeps
    /// ES's.
    #[test]
    fn batocera_theme_icons_replace_the_bundled_ones() {
        let _lock = test_util::settings_lock();
        let dir = tempfile::tempdir().unwrap();
        let east = dir.path().join("east.png");
        image::RgbaImage::from_pixel(3, 5, image::Rgba([255, 255, 255, 255]))
            .save(&east)
            .unwrap();
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="detailed">
                 <helpsystem name="help">
                   <iconA>{}</iconA>
                   <iconB>{}/missing.png</iconB>
                   <glowSize>2</glowSize><glowColor>000000FF</glowColor>
                 </helpsystem>
               </view>"#,
            east.display(),
            dir.path().display()
        ));
        let mut style = HelpStyle::new();
        style.apply_theme(&theme, "detailed");
        assert_eq!(style.glow_size, 2);
        assert_eq!(style.glow_color, 0x000000FF);
        // an unbounded size is reduced (baked per label on the UI thread)
        let huge = test_util::theme_batocera(
            r#"<view name="detailed"><helpsystem name="help">
                 <glowSize>900</glowSize><glowColor>000000FF</glowColor>
               </helpsystem></view>"#,
        );
        let mut huge_style = HelpStyle::new();
        huge_style.apply_theme(&huge, "detailed");
        assert_eq!(
            huge_style.glow_size,
            crate::core::renderer::effects::MAX_GLOW_SIZE
        );
        let mut help = HelpComponent::new();
        let bundled_b = help.get_icon_texture("b").unwrap().get_size();
        assert_ne!(
            help.get_icon_texture("a").unwrap().get_size(),
            Vec2i::new(3, 5)
        );
        help.set_style(&style);
        // the cache is cleared and the theme's image taken
        assert_eq!(
            help.get_icon_texture("a").unwrap().get_size(),
            Vec2i::new(3, 5)
        );
        // a missing file falls back on the bundled icon
        assert_eq!(help.get_icon_texture("b").unwrap().get_size(), bundled_b);

        let retropie = test_util::theme(
            r#"<view name="detailed"><helpsystem name="help"><textColor>112233FF</textColor></helpsystem></view>"#,
        );
        let mut style = HelpStyle::new();
        style.apply_theme(&retropie, "detailed");
        assert!(style.icon_map.is_empty());
    }

    #[test]
    fn show_help_prompts_off_means_no_grid() {
        let _lock = test_util::settings_lock();
        settings::set_bool("ShowHelpPrompts", false);
        let mut help = HelpComponent::new();
        help.set_prompts(&[p("a", "ok")]);
        assert!(help.grid().is_none());
        settings::set_bool("ShowHelpPrompts", true);
        help.clear_prompts();
        assert!(help.grid().is_none());
        // no grid: setOpacity must not crash
        help.set_opacity(10);
    }
}
