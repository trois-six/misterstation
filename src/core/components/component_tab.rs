//! A horizontal row of tabs (Batocera's `ComponentTab`, feature P10).
//!
//! Tabs are labels side by side, separated by vertical lines; LEFT/RIGHT
//! move the selection, which is shown in the menu title color with a bar
//! under it. Built on [`IList`] (`LIST_SCROLL_STYLE_SLOW`,
//! `LIST_NEVER_LOOP`), each tab carrying a value (its label by default).
//! When the tabs are wider than the row, the row scrolls to keep the
//! selected tab visible.
//!
//! Only built for menus that have tabs ([`MenuComponent::new_tabbed`]).
//!
//! [`MenuComponent::new_tabbed`]: super::menu_component::MenuComponent::new_tabbed

use std::cell::RefCell;
use std::rc::Rc;

use super::i_list::{
    CursorState, Entry, IList, IListComponent, LIST_SCROLL_STYLE_SLOW, ListLoopType,
};
use super::menu_theme::menu_theme;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2i, Vec3};
use crate::core::renderer::{self, Blend};

/// `PADDING_PX`: the horizontal padding on each side of a tab label.
fn padding_px() -> f32 {
    renderer::get_screen_width() as f32 * 0.015
}

/// `SELECTOR_PX`: the height of the bar under the selected tab.
fn selector_px() -> f32 {
    renderer::get_screen_width() as f32 * 0.0025
}

/// A tab: its label (a `TextComponent` with `PADDING_PX` on each side,
/// centered).
pub struct TabLabel {
    base: GuiComponentBase,
    text: TextComponent,
}

impl TabLabel {
    /// The tab `label` in the menu text font and color.
    pub fn new(label: &str) -> Self {
        let theme = menu_theme();
        let text = TextComponent::with_text(
            label,
            theme.text_font(),
            theme.text_color,
            crate::core::resources::font::Alignment::Center,
        );
        let mut tab = Self {
            base: GuiComponentBase::new(),
            text,
        };
        let size = tab.text.get_size();
        tab.set_size(size.x + 2.0 * padding_px(), size.y);
        tab
    }

    /// `setColor`.
    pub fn set_color(&mut self, color: u32) {
        self.text.set_color(color);
    }

    /// The label.
    #[cfg(test)]
    pub fn text(&self) -> &TextComponent {
        &self.text
    }
}

impl GuiComponent for TabLabel {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        // centered vertically
        let size = self.base.size();
        let text_size = self.text.get_size();
        self.text
            .set_position(padding_px(), (size.y - text_size.y) / 2.0, 0.0);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.text.render(&trans);
    }

    fn get_value(&self) -> String {
        self.text.text().to_owned()
    }
}

/// `struct ComponentTabItem` with its one element (`resize_height`,
/// `invert_when_selected`: both true).
#[derive(Clone)]
pub struct ComponentTabItem {
    pub label: Rc<RefCell<TabLabel>>,
}

/// `std::function<void(CursorState state)>` of `setCursorChangedCallback`.
pub type TabChangedCallback = Rc<dyn Fn(CursorState)>;

/// `class ComponentTab : public IList<ComponentTabItem, std::string>`.
pub struct ComponentTab {
    base: GuiComponentBase,
    list: IList<ComponentTabItem, String>,

    focused: bool,

    selector_bar_offset: f32,
    camera_offset: f32,

    cursor_changed_callback: Option<TabChangedCallback>,
    /// Batocera's `mHotTab` (I8): the tab under the mouse, -1 for none.
    hot_tab: i32,
}

impl Default for ComponentTab {
    fn default() -> Self {
        Self::new()
    }
}

impl ComponentTab {
    /// `ComponentTab(window)`.
    pub fn new() -> Self {
        Self {
            base: GuiComponentBase::new(),
            list: IList::new(&LIST_SCROLL_STYLE_SLOW, ListLoopType::NeverLoop),
            focused: false,
            selector_bar_offset: 0.0,
            hot_tab: -1,
            camera_offset: 0.0,
            cursor_changed_callback: None,
        }
    }

    /// `addTab(label, value = "", setCursorHere = false)`: the value is the
    /// label when empty.
    pub fn add_tab(&mut self, label: &str, value: &str, set_cursor_here: bool) {
        let tab = ComponentTabItem {
            label: gui_component::make(TabLabel::new(label)),
        };
        self.add_tab_item(
            tab,
            if value.is_empty() { label } else { value },
            set_cursor_here,
        );
    }

    /// `addTab(row, value, setCursorHere)`.
    pub fn add_tab_item(&mut self, row: ComponentTabItem, value: &str, set_cursor_here: bool) {
        self.base.add_child(row.label.clone());
        self.add(Entry {
            name: String::new(),
            object: value.to_owned(),
            data: row,
        });

        let last = self.list.entries.len() - 1;
        self.update_element_size(last);
        self.update_element_position(last);

        if set_cursor_here {
            self.list.cursor = last as i32;
            self.on_cursor_changed(CursorState::Stopped);
        }
    }

    /// `moveCursor`.
    #[cfg(test)]
    pub fn move_cursor(&mut self, amt: i32) -> bool {
        let ret = self.list_input(amt);
        self.list_input(0);
        ret
    }

    /// `getCursorId` / `getCursorIndex`.
    pub fn get_cursor_id(&self) -> i32 {
        self.list.cursor
    }

    /// `getTotalTabWidth`.
    #[cfg(test)]
    pub fn get_total_tab_width(&self) -> f32 {
        self.list.entries.iter().map(|e| tab_width(&e.data)).sum()
    }

    /// `getTabWidth(int row)`.
    #[cfg(test)]
    pub fn get_tab_width(&self, row: i32) -> f32 {
        tab_width(&self.list.entries[row as usize].data)
    }

    /// `setCursorChangedCallback`.
    pub fn set_cursor_changed_callback(&mut self, callback: Option<TabChangedCallback>) {
        self.cursor_changed_callback = callback;
    }

    /// `mSelectorBarOffset`.
    #[cfg(test)]
    pub fn selector_bar_offset(&self) -> f32 {
        self.selector_bar_offset
    }

    /// `mCameraOffset`.
    #[cfg(test)]
    pub fn camera_offset(&self) -> f32 {
        self.camera_offset
    }

    /// `updateCameraOffset`: scrolls so that the selected tab's right edge
    /// is visible.
    fn update_camera_offset(&mut self) {
        let total_width = self.base.size().x;

        let cursor = self.list.cursor;
        if cursor >= 0 && (cursor as usize) < self.list.entries.len() {
            let right = (self.selector_bar_offset
                + tab_width(&self.list.entries[cursor as usize].data))
                as i32 as f32;
            self.camera_offset = if right > total_width {
                right - total_width
            } else {
                0.0
            };
        } else {
            self.camera_offset = 0.0;
        }
    }

    /// `updateElementPosition`: the tab, centered in its column, after the
    /// previous ones.
    fn update_element_position(&self, index: usize) {
        let mut x_offset = 0.0;
        for e in &self.list.entries[..index] {
            x_offset += tab_width(&e.data);
        }

        // assumes updateElementSize has already been called
        let row = &self.list.entries[index].data;
        let col_width = tab_width(row);

        let mut comp = row.label.borrow_mut();
        let w = comp.get_size().x;
        comp.set_position((col_width - w) / 2.0 + x_offset, 0.0, 0.0);
    }

    /// `updateElementSize`: the tab is as high as the row.
    fn update_element_size(&self, index: usize) {
        let height = self.base.size().y;
        let mut comp = self.list.entries[index].data.label.borrow_mut();
        let w = comp.get_size().x;
        comp.set_size(w, height);
    }
}

/// `getTabWidth(const ComponentTabItem&)`.
fn tab_width(row: &ComponentTabItem) -> f32 {
    row.label.borrow().get_size().x
}

impl IListComponent for ComponentTab {
    type EntryData = ComponentTabItem;
    type UserData = String;

    fn ilist(&self) -> &IList<ComponentTabItem, String> {
        &self.list
    }
    fn ilist_mut(&mut self) -> &mut IList<ComponentTabItem, String> {
        &mut self.list
    }

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self, state: CursorState) {
        // update the selector bar position
        // in the future this might be animated
        self.selector_bar_offset = 0.0;
        for i in 0..self.list.cursor as usize {
            self.selector_bar_offset += tab_width(&self.list.entries[i].data);
        }

        self.update_camera_offset();

        // this is terribly inefficient but we don't know what we came from so...
        if self.size() != 0 {
            for e in &self.list.entries {
                e.data.label.borrow_mut().on_focus_lost();
            }
            self.list.entries[self.list.cursor as usize]
                .data
                .label
                .borrow_mut()
                .on_focus_gained();
        }

        if let Some(cb) = self.cursor_changed_callback.clone() {
            cb(state);
        }

        self.update_help_prompts();
    }
}

impl GuiComponent for ComponentTab {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        for i in 0..self.list.entries.len() {
            self.update_element_size(i);
            self.update_element_position(i);
        }

        self.update_camera_offset();
    }

    /// Batocera's `ComponentTab::hitTest` (I8): the tab under the
    /// pointer.
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        use crate::core::mouse::{self, screen_rect};
        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();
        let mut hot = -1;
        let mut hit = false;
        let mut rect = screen_rect(&trans, size);
        if x != -1 && y != -1 && rect.contains(x, y) {
            hit = true;
            let mut rx = 0.0;
            for (i, entry) in self.list.entries.iter().enumerate() {
                let width = tab_width(&entry.data);
                if rx - self.camera_offset + width >= 0.0 {
                    rect.x =
                        ((rx - self.camera_offset) * trans.m[0] + trans.translation().x) as i32;
                    rect.w = (width * trans.m[0]) as i32;
                    if rect.contains(x, y) {
                        hot = i as i32;
                        break;
                    }
                }
                rx += width;
                if rx - self.camera_offset > size.x {
                    break;
                }
            }
            hits.push_self();
        }
        if std::mem::replace(&mut self.hot_tab, hot) != hot {
            hits.set_changed();
        }
        trans.translate(Vec3::new(-self.camera_offset, 0.0, 0.0));
        for child in &self.base.children {
            hit |= mouse::hit_test_child(child, x, y, &trans, hits);
        }
        hit
    }

    /// Batocera's `ComponentTab::onMouseClick`: a press selects the tab
    /// under the pointer (the tabs do not scroll to it).
    ///
    /// Batocera quirk kept: its release compares the tab with the hover
    /// it has just cleared, so no OK follows (A on a tab bar does
    /// nothing anyway).
    fn on_mouse_click(&mut self, button: i32, pressed: bool, _x: i32, _y: i32) -> Option<bool> {
        use crate::core::mouse;
        if button != 1 {
            return Some(false);
        }
        if pressed {
            if self.hot_tab >= 0 {
                let camera = self.camera_offset;
                self.list.cursor = self.hot_tab;
                self.on_cursor_changed(CursorState::Stopped);
                self.camera_offset = camera;
            }
            mouse::set_mouse_capture(self.id());
        } else if mouse::has_mouse_capture(self.id()) {
            mouse::release_mouse_capture();
            self.hot_tab = -1;
        }
        Some(true)
    }

    fn on_focus_lost(&mut self) {
        self.focused = false;
    }

    fn on_focus_gained(&mut self) {
        self.focused = true;
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if self.size() == 0 {
            return false;
        }

        // input handler didn't consume the input - try to scroll
        if config.is_mapped_like("left", input) {
            return self.list_input(if input.value != 0 { -1 } else { 0 });
        } else if config.is_mapped_like("right", input) {
            return self.list_input(if input.value != 0 { 1 } else { 0 });
        }

        false
    }

    fn update(&mut self, delta_time: i32) {
        self.list_update(delta_time);

        if self.size() != 0 {
            // update our currently selected row
            self.list.entries[self.list.cursor as usize]
                .data
                .label
                .borrow_mut()
                .update(delta_time);
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if self.size() == 0 {
            return;
        }

        let theme = menu_theme();
        let selector_color = theme.text_selector_color;
        let selector_gradient_color = theme.text_selector_gradient_color;
        let selected_color = theme.title_color;
        let bg_color = theme.background_color;
        let separator_color = theme.text_separator_color;
        let selector_gradient_horz = theme.text_selector_gradient_horizontal;

        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();

        // clip everything to be inside our bounds
        let dim = trans * Vec3::new(size.x, size.y, 0.0) - trans.translation();
        renderer::push_clip_rect(
            Vec2i::new(trans.translation().x as i32, trans.translation().y as i32),
            Vec2i::new(math::round(dim.x) as i32, math::round(dim.y + 1.0) as i32),
        );

        // scroll the camera
        trans.translate(Vec3::new(-math::round(self.camera_offset), 0.0, 0.0));

        // draw our entries
        let cursor = self.list.cursor as usize;
        let mut x = 0.0;
        for (i, entry) in self.list.entries.iter().enumerate() {
            let width = tab_width(&entry.data);
            // Batocera (I8): the tab under the mouse is darker
            if i as i32 == self.hot_tab {
                renderer::set_matrix(&trans);
                renderer::draw_rect(x, 0.0, width, size.y, 0x0000_0010, 0x0000_0010);
            }
            if i != cursor {
                let mut label = entry.data.label.borrow_mut();
                label.set_color(theme.text_color);
                label.render(&trans);
            }

            x += width;
            if x - self.camera_offset > size.x {
                break;
            }
        }

        // custom rendering
        renderer::set_matrix(&trans);

        let selected_tab_width = tab_width(&self.list.entries[cursor].data);

        if selector_color != bg_color && (selector_color & 0xFF) != 0x00 {
            let (y, h) = if self.focused {
                (0.0, size.y)
            } else {
                (size.y - selector_px(), selector_px())
            };
            renderer::draw_rect_ex(
                self.selector_bar_offset,
                y,
                selected_tab_width,
                h,
                bg_color,
                bg_color,
                false,
                Blend::Zero,
                Blend::OneMinusSrcColor,
            );
            renderer::draw_rect_ex(
                self.selector_bar_offset,
                y,
                selected_tab_width,
                h,
                selector_color,
                selector_gradient_color,
                selector_gradient_horz,
                Blend::One,
                Blend::One,
            );
        }

        {
            let mut label = self.list.entries[cursor].data.label.borrow_mut();
            label.set_color(selected_color);
            label.render(&trans);
        }

        // reset matrix if one of these components changed it
        renderer::set_matrix(&trans);

        // draw separators
        let mut x = 0.0;
        for e in &self.list.entries {
            renderer::draw_rect(x, 0.0, 1.0, size.y, separator_color, separator_color);
            x += tab_width(&e.data);
        }

        renderer::draw_rect(x, 0.0, 1.0, size.y, separator_color, separator_color);
        renderer::pop_clip_rect();
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        if self.size() == 0 {
            return Vec::new();
        }

        let mut prompts = self.list.entries[self.list.cursor as usize]
            .data
            .label
            .borrow_mut()
            .get_help_prompts();

        if self.size() > 1 {
            let add_move_prompt = !prompts
                .iter()
                .any(|(button, _)| button == "up/down" || button == "up/down/left/right");

            if add_move_prompt {
                // Batocera bug fixed: "up/down" for tabs moved with
                // left/right.
                prompts.push(("left/right".to_owned(), "choose".to_owned()));
            }
        }

        prompts
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_LEFT, SDLK_RIGHT};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::math::Vec2;

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [("left", SDLK_LEFT), ("right", SDLK_RIGHT)] {
            c.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        c
    }

    fn key(id: i32, value: i32) -> Input {
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    fn tabs(labels: &[&str], width: f32) -> ComponentTab {
        let mut t = ComponentTab::new();
        t.set_size(width, 40.0);
        for l in labels {
            t.add_tab(l, "", false);
        }
        t
    }

    #[test]
    fn a_click_selects_the_tab_under_the_pointer() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::mouse::reset_for_test();
        let mut t = tabs(&["SCRAPE", "OPTIONS", "ACCOUNTS"], 700.0);
        let w0 = t.get_tab_width(0);
        let mut hits = crate::core::mouse::HitTest::new();
        assert!(t.hit_test(w0 as i32 + 5, 20, &Transform::IDENTITY, &mut hits));
        assert_eq!(t.hot_tab, 1);
        assert_eq!(t.on_mouse_click(1, true, w0 as i32 + 5, 20), Some(true));
        assert_eq!(t.get_selected(), "OPTIONS");
        assert_eq!(t.on_mouse_click(1, false, w0 as i32 + 5, 20), Some(true));
        assert_eq!(t.hot_tab, -1);
        assert_eq!(t.on_mouse_click(3, true, 5, 20), Some(false));
        // outside the bar: no tab
        let mut hits = crate::core::mouse::HitTest::new();
        assert!(!t.hit_test(5, 200, &Transform::IDENTITY, &mut hits));
        assert_eq!(t.hot_tab, -1);
    }

    #[test]
    fn tabs_are_laid_out_side_by_side() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let t = tabs(&["SCRAPE", "OPTIONS", "ACCOUNTS"], 700.0);
        let pad = 1280.0 * 0.015;
        let w0 = t.get_tab_width(0);
        let label = t.list.entries[0].data.label.borrow();
        assert_eq!(w0, label.text().get_size().x + 2.0 * pad);
        assert_eq!(label.get_size().y, 40.0);
        drop(label);
        let second = t.list.entries[1].data.label.borrow();
        assert_eq!(second.get_position(), Vec3::new(w0, 0.0, 0.0));
        assert_eq!(
            t.get_total_tab_width(),
            w0 + t.get_tab_width(1) + t.get_tab_width(2)
        );
        // value defaults to the label
        assert_eq!(t.get_selected(), "SCRAPE");
    }

    #[test]
    fn left_right_move_and_call_back() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let mut t = tabs(&["A", "B", "C"], 700.0);
        let calls = Rc::new(Cell::new(0));
        let c = calls.clone();
        t.set_cursor_changed_callback(Some(Rc::new(move |_| c.set(c.get() + 1))));
        assert!(t.input(&cfg, key(SDLK_RIGHT, 1)));
        t.input(&cfg, key(SDLK_RIGHT, 0));
        assert_eq!(t.get_cursor_id(), 1);
        assert_eq!(t.selector_bar_offset(), t.get_tab_width(0));
        assert!(t.input(&cfg, key(SDLK_LEFT, 1)));
        t.input(&cfg, key(SDLK_LEFT, 0));
        assert_eq!(t.get_cursor_id(), 0);
        // never loops
        assert!(!t.input(&cfg, key(SDLK_LEFT, 1)));
        t.input(&cfg, key(SDLK_LEFT, 0));
        assert!(calls.get() >= 2);

        // add_tab with set_cursor_here and a value
        t.add_tab("D", "value-d", true);
        assert_eq!(t.get_cursor_id(), 3);
        assert_eq!(t.get_selected(), "value-d");
    }

    #[test]
    fn camera_keeps_the_selected_tab_visible() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut t = tabs(&["FIRST TAB", "SECOND TAB", "THIRD TAB"], 150.0);
        assert_eq!(t.camera_offset(), 0.0);
        t.move_cursor(2);
        let right = (t.get_total_tab_width()) as i32 as f32;
        assert_eq!(t.camera_offset(), right - 150.0);
    }

    #[test]
    fn render_colors_selector_and_separators() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let mut t = tabs(&["A", "B"], 700.0);
        t.render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the unselected tab is in the text color, the selected one in the
        // title color
        assert_eq!(
            t.list.entries[1].data.label.borrow().text().get_opacity(),
            0xFF
        );
        // underline bar: clear then add the selector color
        let bar: Vec<_> = cmds
            .iter()
            .filter(|c| c.src == Blend::Zero || (c.src == Blend::One && c.dst == Blend::One))
            .collect();
        assert_eq!(bar.len(), 2);
        let sel = 1280.0f32 * 0.0025;
        assert_eq!(bar[0].verts[0].pos, Vec2::new(0.0, (40.0 - sel).round()));
        assert_eq!(bar[1].verts[0].col, 0x878787FF);
        // 3 separators: before each tab and at the end
        let seps = cmds.iter().filter(|c| c.verts[0].col == 0xC6C7C6FF).count();
        assert_eq!(seps, 3);
    }
}
