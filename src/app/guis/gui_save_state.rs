//! Batocera's SAVESTATE MANAGER (`GuiSaveState`, K3), re-implemented from
//! its behavior; not part of RetroPie ES.
//!
//! A panel over the lower 40 % of the screen, in the menu's colors: START
//! NEW GAME, START NEW AUTO SAVE (auto save on and none yet), then each
//! state of the game with its screenshot, its slot (or AUTO SAVE, or only
//! its date for incremental states) and date, and the emulator and core
//! it belongs to when they are not the game's current ones. The game's
//! current emulator's states come first; then the newest first
//! (incremental states) or by slot.
//!
//! A launches the game from the selected entry, Y deletes the state (and
//! renumbers the slots), X copies it to the next free slot; B or L3
//! closes. Left / right move.
//!
//! Lean: Batocera builds the strip with an image grid and a theme parsed
//! from an XML string; here the tiles are a pool of an image and a text
//! per visible column, reassigned when the strip scrolls. The screenshots
//! load (in the background with `AsyncFileIO`) when their tile shows:
//! about six small textures. Nothing exists until the picker opens.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::FileDataRef;
use crate::app::save_states::{self, GameStates, state::SLOT_AUTO, state::SaveState};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::menu_component::MenuFrameShader;
use crate::core::components::menu_theme;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{
    self, ANIMATE_TO_DURATION, AnimateTo, GuiComponent, GuiComponentBase, animate_flags,
    step_animate_to,
};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer;
use crate::core::resources::font::Alignment;
use crate::core::settings;
use crate::core::window;

/// `WINDOW_HEIGHT`: 40 % of the screen.
const WINDOW_HEIGHT_PERC: f32 = 0.40;
/// `static int slots = 6`: the tiles across a 16:9 screen.
const SLOTS: f32 = 6.0;
/// `cellProportion`.
const CELL_PROPORTION: f32 = 1.77;
/// The grid's `<margin>` (screen proportions).
const MARGIN: Vec2 = Vec2 { x: 0.01, y: 0.02 };
/// The tiles' `<padding>`, in pixels.
const TILE_PADDING: f32 = 8.0;
/// The label's share of a tile (`<size>1 0.30</size>`).
const LABEL_HEIGHT_PERC: f32 = 0.30;
/// `gridtile.image` color, and selected.
const IMAGE_COLOR: u32 = 0xD0D0_D0D0;
const IMAGE_COLOR_SELECTED: u32 = 0xFFFF_FFFF;
/// `gridtile:selected` text color (Batocera's menu `Text.selectedColor`).
const TEXT_SELECTED_COLOR: u32 = 0xFFFF_FFFF;

/// An entry of the strip (`SaveStateItem`).
#[derive(Debug, Clone)]
pub struct Item {
    pub label: String,
    pub image: String,
    pub state: SaveState,
}

/// `loadGrid()`'s entries for a game's states.
pub fn build_items(
    states: &GameStates,
    autosave_setting: bool,
    incremental_setting: bool,
) -> Vec<Item> {
    let incremental_save_states = incremental_setting && states.supports_incremental;
    let is_incremental = |s: &SaveState| {
        // Batocera's `a && b ? c : d`: `(a && b) ? c : d`
        match (&s.config, incremental_setting) {
            (Some(c), true) => c.incremental,
            _ => incremental_save_states,
        }
    };
    let is_active = |s: &SaveState| {
        s.config
            .as_ref()
            .is_some_and(|c| c.is_active_config(&states.emulator, &states.core))
    };

    let mut list: Vec<&SaveState> = states.states.iter().map(|s| &**s).collect();
    list.sort_by(|a, b| {
        // Show active emulator first
        if let (Some(ca), Some(cb)) = (&a.config, &b.config)
            && !ca.equals(cb)
        {
            return is_active(b).cmp(&is_active(a));
        }
        if is_incremental(a) {
            return b.creation_date.cmp(&a.creation_date);
        }
        a.slot.cmp(&b.slot)
    });

    let mut items = vec![Item {
        label: tr("START NEW GAME").to_owned(),
        image: String::new(),
        state: save_states::new_game_state(),
    }];

    if states.supports_auto_save && autosave_setting && !list.iter().any(|s| s.slot == SLOT_AUTO) {
        items.push(Item {
            label: tr("START NEW AUTO SAVE").to_owned(),
            image: String::new(),
            state: save_states::new_auto_save_state(),
        });
    }

    for item in list {
        let mut coreinfo = String::new();
        if let Some(c) = &item.config
            && !c.emulator.is_empty()
            && !is_active(item)
        {
            coreinfo = if c.core.is_empty() || c.emulator == c.core {
                format!("\n{}", c.emulator)
            } else {
                format!("\n{}: {}", c.emulator, c.core)
            };
        }

        let date = item.creation_date_string();
        let label = if item.slot == SLOT_AUTO {
            format!("{}\n{date}{coreinfo}", tr("AUTO SAVE"))
        } else if is_incremental(item) {
            format!("{date}{coreinfo}")
        } else {
            format!("SLOT {}\n{date}{coreinfo}", item.slot)
        };
        items.push(Item {
            label,
            image: item.get_screen_shot().to_owned(),
            state: item.clone(),
        });
    }

    items
}

/// The left edge of visible column `i`, relative to the grid.
fn column_x(i: usize, tile_size: Vec2) -> f32 {
    let margin = MARGIN.x * renderer::get_screen_width() as f32;
    i as f32 * (tile_size.x + margin)
}

/// What the picker shows, shared with its message box.
struct Model {
    game: FileDataRef,
    items: Vec<Item>,
    cursor: usize,
    /// The entries changed: the tiles must be reassigned.
    dirty: bool,
}

impl Model {
    /// `loadGrid()`.
    fn load(&mut self) {
        let states = save_states::game_states(&self.game);
        self.items = build_items(
            &states,
            self.game.get_current_game_setting("autosave") == "1",
            save_states::incremental_setting(),
        );
        self.cursor = self.cursor.min(self.items.len().saturating_sub(1));
        self.dirty = true;
    }

    fn selected(&self) -> Option<&Item> {
        self.items.get(self.cursor)
    }
}

/// One visible column of the strip.
struct Tile {
    image: ImageComponent,
    text: TextComponent,
    /// The entry shown, if any.
    item: Option<usize>,
}

/// Batocera's `class GuiSaveState`.
pub struct GuiSaveState {
    base: GuiComponentBase,
    background: NinePatchComponent,
    title: TextComponent,
    model: Rc<RefCell<Model>>,
    tiles: Vec<Tile>,
    /// The first entry shown.
    first: usize,
    /// The grid's area (in the panel) and a tile's size.
    grid_pos: Vec2,
    grid_size: Vec2,
    tile_size: Vec2,
    /// The columns across the grid (fractional: Batocera's `autoLayout`).
    columns: f32,
    /// Batocera's `mBackground.setPostProcessShader(Background.menuShader)`:
    /// inactive without one (every RetroPie theme).
    menu_shader: MenuFrameShader,
    /// Batocera's opening animation (sliding up, fading in), while it
    /// runs.
    opening: Option<AnimateTo>,
    /// Batocera's mouse (I8): the panel under the pointer
    /// (`mBackground.isMouseOver()`), the entry of the tile under it, the
    /// entry pressed again (a click on the selected tile is OK).
    background_hot: bool,
    hot_item: Option<usize>,
    pressed_item: Option<usize>,
}

/// Opens the picker of `game`; A launches the game from the selected
/// entry.
pub fn open(game: &FileDataRef) {
    window::push_gui(gui_component::make(GuiSaveState::new(game)));
}

impl GuiSaveState {
    /// `GuiSaveState(window, game, callback)`.
    pub fn new(game: &FileDataRef) -> Self {
        let theme = menu_theme::menu_theme();
        // Batocera: the menu theme's frame (ES's by default)
        let mut background = NinePatchComponent::new(":/frame.png");
        theme.apply_frame(&mut background);

        let title = TextComponent::with_text(
            tr("SAVESTATE MANAGER"),
            theme.title_font(),
            theme.title_color,
            Alignment::Center,
        );

        let screen_w = renderer::get_screen_width() as f32;
        let screen_h = renderer::get_screen_height() as f32;
        let screen_proportion = screen_w / screen_h;

        let model = Rc::new(RefCell::new(Model {
            game: game.clone(),
            items: Vec::new(),
            cursor: 0,
            dirty: true,
        }));
        model.borrow_mut().load();

        let mut gui = Self {
            base: GuiComponentBase::new(),
            background,
            title,
            model,
            tiles: Vec::new(),
            first: 0,
            grid_pos: Vec2::ZERO,
            grid_size: Vec2::ZERO,
            tile_size: Vec2::ZERO,
            columns: (SLOTS * screen_proportion / CELL_PROPORTION).max(1.0),
            menu_shader: MenuFrameShader::from_menu_theme(),
            opening: None,
            background_hot: false,
            hot_item: None,
            pressed_item: None,
        };

        // centerWindow: slides up from the bottom edge, fading in (with
        // every theme: ES has no such panel)
        let height = (screen_h * WINDOW_HEIGHT_PERC).round();
        gui.set_size(screen_w, height);
        gui.opening = AnimateTo::start(
            &mut gui,
            Vec2::new(0.0, screen_h),
            Vec2::new(0.0, screen_h - height),
            animate_flags::OPACITY | animate_flags::POSITION,
            ANIMATE_TO_DURATION,
        );
        gui
    }

    /// Whether the opening animation runs.
    #[cfg(test)]
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// The entries (tests).
    #[cfg(test)]
    pub fn items(&self) -> Vec<Item> {
        self.model.borrow().items.clone()
    }

    /// The selected entry's index (tests).
    #[cfg(test)]
    pub fn cursor(&self) -> usize {
        self.model.borrow().cursor
    }

    /// The height reserved under the strip for the help prompts.
    fn help_height(&self) -> f32 {
        if !settings::get_bool("ShowHelpPrompts") {
            return self.base.size().y * 0.02;
        }
        let font = menu_theme::menu_theme().text_small_font();
        (font.get_letter_height() * 1.25).round() + renderer::get_screen_height() as f32 * 0.02
    }

    /// Lays the grid out (`onSizeChanged`).
    fn layout(&mut self) {
        let size = self.base.size();
        self.background
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));

        let title_h = self.title.get_font().map_or(0.0, |f| f.get_height(2.0));
        let top = size.y * 0.02;
        self.title.set_position(size.x * 0.01, top, 0.0);
        self.title.set_size(size.x * 0.98, title_h);

        let grid_top = top + title_h + size.y * 0.02;
        let grid_h = (size.y - grid_top - self.help_height()).max(1.0);
        self.grid_pos = Vec2::new(size.x * 0.01, grid_top);
        self.grid_size = Vec2::new(size.x * 0.98, grid_h);

        let screen = Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let margin = Vec2::new(MARGIN.x * screen.x, MARGIN.y * screen.y);
        self.tile_size = Vec2::new(
            (self.grid_size.x - margin.x * (self.columns - 1.0).max(0.0)) / self.columns,
            self.grid_size.y - margin.y,
        );

        // one tile per column that can show, partly or not
        let count = self.columns.ceil() as usize + 1;
        self.tiles = (0..count)
            .map(|_| Tile {
                image: ImageComponent::new(),
                text: TextComponent::with_text(
                    "",
                    menu_theme::menu_theme().text_small_font(),
                    menu_theme::menu_theme().text_color,
                    Alignment::Center,
                ),
                item: None,
            })
            .collect();
        let opacity = self.base.opacity;
        if opacity != 255 {
            for tile in &mut self.tiles {
                tile.image.set_opacity(opacity);
                tile.text.set_opacity(opacity);
            }
        }
        self.model.borrow_mut().dirty = true;
        self.update_tiles();
    }

    /// Scrolls so the cursor's tile is wholly visible, then gives each
    /// tile its entry.
    fn update_tiles(&mut self) {
        let model = self.model.clone();
        let mut model = model.borrow_mut();
        let full = (self.columns.floor() as usize).max(1);
        if model.cursor < self.first {
            self.first = model.cursor;
        } else if model.cursor >= self.first + full {
            self.first = model.cursor + 1 - full;
        }
        if self.first >= model.items.len() {
            self.first = 0;
        }

        let theme = menu_theme::menu_theme();
        let text_h = (self.tile_size.y * LABEL_HEIGHT_PERC).round();
        let tile_size = self.tile_size;
        for (i, tile) in self.tiles.iter_mut().enumerate() {
            let index = self.first + i;
            let item = model.items.get(index);
            let assigned = item.map(|_| index);
            let x = self.grid_pos.x + column_x(i, tile_size);
            let selected = index == model.cursor;

            if model.dirty || tile.item != assigned {
                match item {
                    Some(item) => {
                        tile.image.set_image_async(&item.image, false);
                        tile.text.set_text(&item.label);
                    }
                    None => {
                        tile.image.set_image("", false);
                        tile.text.set_text("");
                    }
                }
                tile.item = assigned;
            }

            let inner = Vec2::new(
                (self.tile_size.x - TILE_PADDING * 2.0).max(1.0),
                (self.tile_size.y - TILE_PADDING * 2.0).max(1.0),
            );
            let image_h = (inner.y - text_h).max(1.0);
            tile.image.set_origin(0.5, 0.5);
            tile.image.set_max_size(inner.x, image_h);
            tile.image.set_position(
                x + self.tile_size.x / 2.0,
                self.grid_pos.y + TILE_PADDING + image_h / 2.0,
                0.0,
            );
            tile.image.set_color_shift(if selected {
                IMAGE_COLOR_SELECTED
            } else {
                IMAGE_COLOR
            });

            tile.text.set_position(
                x + TILE_PADDING,
                self.grid_pos.y + TILE_PADDING + image_h,
                0.0,
            );
            tile.text.set_size(inner.x, text_h);
            tile.text.set_color(if selected {
                TEXT_SELECTED_COLOR
            } else {
                theme.text_color
            });
        }
        model.dirty = false;
        drop(model);
        self.update_help_prompts();
    }

    /// Moves the cursor by `delta` entries (no wrapping).
    fn move_cursor(&mut self, delta: i32) {
        {
            let mut model = self.model.borrow_mut();
            let len = model.items.len() as i32;
            if len == 0 {
                return;
            }
            let cursor = (model.cursor as i32 + delta).clamp(0, len - 1) as usize;
            if cursor == model.cursor {
                return;
            }
            model.cursor = cursor;
            model.dirty = true;
        }
        self.update_tiles();
    }

    /// `delete this`.
    fn close(&self) {
        window::remove_gui(self.id());
    }

    /// A: launches the game from the selected entry.
    fn launch_selected(&mut self) {
        let selected = self.model.borrow().selected().cloned();
        self.close();
        if let Some(item) = selected {
            let game = self.model.borrow().game.clone();
            save_states::launch_from(&game, item.state);
        }
    }

    /// Y: deletes the selected state, after a confirmation.
    fn delete_selected(&mut self) {
        // Batocera bug fixed: Batocera asked to delete START NEW GAME too
        // (nothing was deleted); only a state file can be
        if !self
            .model
            .borrow()
            .selected()
            .is_some_and(|i| !i.state.file_name.is_empty())
        {
            return;
        }
        let model = self.model.clone();
        window::push_gui(gui_component::make(GuiMsgBox::yes_no(
            tr("ARE YOU SURE YOU WANT TO DELETE THIS ITEM?"),
            move || {
                let (game, state) = {
                    let m = model.borrow();
                    let Some(item) = m.selected() else {
                        return;
                    };
                    (m.game.clone(), item.state.clone())
                };
                save_states::delete_state(&game, &state);
                model.borrow_mut().load();
            },
        )));
    }

    /// X: copies the selected state to the next free slot.
    fn copy_selected(&mut self) {
        let (game, state) = {
            let m = self.model.borrow();
            let Some(item) = m.selected().filter(|i| !i.state.file_name.is_empty()) else {
                return;
            };
            (m.game.clone(), item.state.clone())
        };
        if save_states::copy_state_to_free_slot(&game, &state) {
            self.model.borrow_mut().load();
            self.update_tiles();
        }
    }
}

impl GuiComponent for GuiSaveState {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.layout();
    }

    /// Batocera's `GuiSaveState::hitTest` (I8): always hit, as a
    /// full-screen GUI; the panel and the tile under the pointer
    /// (Batocera's grid of states).
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        use crate::core::mouse::screen_rect;
        hits.push_self();
        crate::core::mouse::default_hit_test(self, x, y, parent_trans, hits);
        let trans = *parent_trans * self.get_transform();
        let valid = x != -1 && y != -1;
        let background = trans * self.background.get_transform();
        self.background_hot =
            valid && screen_rect(&background, self.background.get_size()).contains(x, y);
        let mut hot = None;
        if valid {
            for (i, tile) in self.tiles.iter().enumerate() {
                let Some(item) = tile.item else {
                    continue;
                };
                let mut t = trans;
                t.translate(Vec3::new(
                    self.grid_pos.x + column_x(i, self.tile_size),
                    self.grid_pos.y,
                    0.0,
                ));
                if screen_rect(&t, self.tile_size).contains(x, y) {
                    hot = Some(item);
                    break;
                }
            }
        }
        self.hot_item = hot;
        true
    }

    /// Batocera's `GuiSaveState::onMouseClick`: a press outside the panel
    /// closes it; on a tile, the grid's click (the tile is selected, a
    /// click on the selected one launches the game from it).
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        use crate::core::mouse;
        if button != 1 {
            return Some(false);
        }
        // Owner's decision (2026-11-27), a deviation from Batocera: a gun's
        // shot that is not on a state's tile is no element's: it is OK on
        // the selected state, inside the panel or outside it (see
        // `mouse::gun_menu_shot`)
        if mouse::gun_menu_shot()
            && if pressed {
                self.hot_item.is_none()
            } else {
                !mouse::has_mouse_capture(self.id())
            }
        {
            return Some(false);
        }
        if pressed {
            if !self.background_hot {
                self.close();
                return Some(true);
            }
            self.pressed_item = None;
            if let Some(item) = self.hot_item {
                let cursor = self.model.borrow().cursor;
                if item == cursor {
                    self.pressed_item = Some(item);
                } else {
                    self.move_cursor(item as i32 - cursor as i32);
                }
            }
            mouse::set_mouse_capture(self.id());
        } else if mouse::has_mouse_capture(self.id()) {
            mouse::release_mouse_capture();
            if let Some(item) = self.pressed_item.take()
                && self.hot_item == Some(item)
            {
                window::defer(|| crate::core::input_manager::send_mouse_click(1));
            }
        }
        Some(true)
    }

    /// The grid's wheel: one state per notch.
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.move_cursor(-delta);
        true
    }

    /// Batocera's prompt action: BACK closes.
    fn help_prompt_action(&mut self, button: &str) -> bool {
        if button == input_config::button_back() {
            self.close();
            return true;
        }
        false
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value == 0 {
            return false;
        }

        if config.is_mapped_to(input_config::button_back(), input)
            || config.is_mapped_to("leftthumb", input)
        {
            self.close();
            return true;
        }

        if config.is_mapped_to(input_config::button_ok(), input) {
            self.launch_selected();
            return true;
        }

        if config.is_mapped_to(crate::core::input_config::button_y(), input) {
            self.delete_selected();
            return true;
        }

        if config.is_mapped_to(crate::core::input_config::button_x(), input) {
            self.copy_selected();
            return true;
        }

        if config.is_mapped_like("left", input) {
            self.move_cursor(-1);
            return true;
        }
        if config.is_mapped_like("right", input) {
            self.move_cursor(1);
            return true;
        }

        false
    }

    /// `GuiComponent::setOpacity`: the panel's parts fade with it (only the
    /// opening animation changes it).
    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        let theme = menu_theme::menu_theme();
        self.background
            .set_edge_color(menu_theme::apply_color_opacity(
                theme.background_color,
                opacity,
            ));
        self.background
            .set_center_color(menu_theme::apply_color_opacity(
                theme.frame.center_color,
                opacity,
            ));
        self.title.set_opacity(opacity);
        for tile in &mut self.tiles {
            tile.image.set_opacity(opacity);
            tile.text.set_opacity(opacity);
        }
    }

    fn update(&mut self, delta_time: i32) {
        if self.model.borrow().dirty {
            self.update_tiles();
        }
        self.base.update_self(delta_time);
        if self.opening.is_some() {
            step_animate_to(self, |g| &mut g.opening);
        }
        for tile in &mut self.tiles {
            tile.image.update(delta_time);
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();

        match &self.opening {
            // sliding in: computed at rest, drawn where the panel is
            Some(opening) => {
                let to = opening.to();
                let mut rest = *parent_trans;
                rest.translate(Vec3::new(to.x, to.y, 0.0));
                let opacity = self.base.opacity;
                self.menu_shader
                    .render_scaled(&mut self.background, &rest, &trans, opacity);
            }
            None => self.menu_shader.render(&mut self.background, &trans),
        }
        self.background.render(&trans);
        self.title.render(&trans);

        let clip_pos = trans * Vec3::new(self.grid_pos.x, self.grid_pos.y, 0.0);
        renderer::push_clip_rect(
            Vec2i::new(clip_pos.x as i32, clip_pos.y as i32),
            Vec2i::new(self.grid_size.x as i32, self.grid_size.y as i32),
        );

        let cursor = self.model.borrow().cursor;
        let theme = menu_theme::menu_theme();
        for (i, tile) in self.tiles.iter_mut().enumerate() {
            if tile.item.is_none() {
                continue;
            }
            if tile.item == Some(cursor) {
                renderer::set_matrix(&trans);
                let color =
                    menu_theme::apply_color_opacity(theme.text_selector_color, self.base.opacity);
                renderer::draw_rect(
                    self.grid_pos.x + column_x(i, self.tile_size),
                    self.grid_pos.y,
                    self.tile_size.x,
                    self.tile_size.y,
                    color,
                    color,
                );
            }
            tile.image.render(&trans);
            tile.text.render(&trans);
        }

        renderer::pop_clip_rect();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        let mut prompts = vec![
            (input_config::button_back().to_owned(), "back".to_owned()),
            (input_config::button_ok().to_owned(), "launch".to_owned()),
        ];
        if self
            .model
            .borrow()
            .selected()
            .is_some_and(|i| !i.state.file_name.is_empty())
        {
            prompts.push(("y".to_owned(), "delete".to_owned()));
            prompts.push(("x".to_owned(), "copy to free slot".to_owned()));
        }
        prompts
    }
}

#[cfg(test)]
#[path = "gui_save_state/tests.rs"]
mod tests;
