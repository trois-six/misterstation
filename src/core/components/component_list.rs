//! Port of `es-core/src/components/ComponentList.{h,cpp}`.
//!
//! A vertical list of rows ([`ComponentListRow`]), each made of components
//! laid out left to right, built on [`IList`] with
//! `LIST_SCROLL_STYLE_SLOW` / `LIST_NEVER_LOOP`.
//!
//! ES only ever creates a `ComponentList` with `std::make_shared`;
//! [`ComponentList::new`] returns the shared handle too, because the list
//! keeps a weak reference to itself: it stands for the `mParent` pointer of
//! its row elements, which `OptionListComponent` and
//! `DateTimeEditComponent` use to call `mParent->onSizeChanged()` (see
//! [`notify_parent_size_changed`]).
//!
//! # Settings-menu framework (Batocera, features A4 and P10)
//!
//! The new menus add, on top of ES's list:
//!
//! * rows that cannot be selected, among them group headers
//!   ([`ComponentList::add_group`]): the cursor skips them;
//! * a user data string per row ([`ComponentList::add_row_ex`],
//!   [`ComponentList::get_selected_user_data`]), removal of rows, clearing
//!   ([`ComponentList::clear_rows`]);
//! * an update policy ([`UpdateType`]) and a read-only mode;
//! * a scrollbar, built only when the menu theme has one.
//!
//! None of it changes a list made of ES's rows: their layout, input and
//! rendering are ES's. Rows outside the visible area are not drawn (they
//! were clipped away in ES), which keeps long lists (file browser) cheap.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::i_list::{
    CursorState, Entry, IList, IListComponent, LIST_SCROLL_STYLE_SLOW, ListLoopType,
};
use super::menu_theme::menu_theme;
use super::scrollbar_component::ScrollbarComponent;
use super::text_component::TextComponent;
use crate::core::gui_component::{self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::locale;
use crate::core::math::{self, Transform, Vec2i, Vec3};
use crate::core::renderer::{self, Blend};
use crate::core::resources::font::Alignment;
use crate::core::text_to_speech;
use crate::core::window;

mod mouse;

const TOTAL_HORIZONTAL_PADDING_PX: i32 = 20;

/// ES's separator color (Batocera's default `Text.separatorColor`).
const SEPARATOR_COLOR: u32 = 0xC6C7C6FF;

/// `ComponentListRow::input_handler`: called with the input while the row
/// is highlighted; returns true if the input has been consumed. Shared
/// because ES copies rows (`addRow` takes a copy, and GUIs reuse a row
/// object, handler included, for the next row).
pub type InputHandler = Rc<dyn Fn(&InputConfig, Input) -> bool>;

/// `std::function<void(CursorState state)>` of `setCursorChangedCallback`.
pub type CursorChangedCallback = Rc<dyn Fn(CursorState)>;

/// `ComponentListFlags::UpdateType`: which rows `update` reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateType {
    /// Every row (descriptions scrolling while the menu is shown).
    Always,
    /// The selected row only (ES's behavior).
    #[default]
    WhenSelected,
    /// No row.
    Never,
}

/// `struct ComponentListElement`.
#[derive(Clone)]
pub struct ComponentListElement {
    pub component: ComponentRef,
    pub resize_width: bool,
    pub invert_when_selected: bool,
}

impl ComponentListElement {
    /// `ComponentListElement(cmp, resize_w = true, inv = true)`.
    pub fn new(cmp: ComponentRef, resize_w: bool, inv: bool) -> Self {
        Self {
            component: cmp,
            resize_width: resize_w,
            invert_when_selected: inv,
        }
    }
}

/// `struct ComponentListRow`.
#[derive(Clone)]
pub struct ComponentListRow {
    pub elements: Vec<ComponentListElement>,

    /// The input handler is called when the user enters any input while
    /// this row is highlighted (including up/down). Return false to let the
    /// list try to use it or true if the input has been consumed. If no
    /// input handler is supplied (`None`), the default behavior is to
    /// forward the input to the rightmost element in the currently selected
    /// row.
    pub input_handler: Option<InputHandler>,

    /// Whether the cursor can stop on this row (Batocera; ES's rows all
    /// can). An unselectable row is laid out without the horizontal
    /// padding.
    pub selectable: bool,
    /// Whether this row is a group header (Batocera).
    pub group: bool,
    /// Whether every element learns that the row is selected or not
    /// (`onFocusGained` / `onFocusLost`), as in Batocera, instead of only
    /// the rightmost one, as in ES. Set by the rows that need it (a
    /// description that scrolls while selected).
    pub focus_all_elements: bool,
}

impl Default for ComponentListRow {
    fn default() -> Self {
        Self {
            elements: Vec::new(),
            input_handler: None,
            selectable: true,
            group: false,
            focus_all_elements: false,
        }
    }
}

impl ComponentListRow {
    pub fn new() -> Self {
        Self::default()
    }

    /// `addElement(component, resize_width, invert_when_selected = true)`.
    pub fn add_element(
        &mut self,
        component: ComponentRef,
        resize_width: bool,
        invert_when_selected: bool,
    ) {
        let element = ComponentListElement::new(component, resize_width, invert_when_selected);
        // Batocera (T3): a right-to-left row is mirrored, its first element
        // (the label) on the right
        if locale::is_rtl() {
            self.elements.insert(0, element);
        } else {
            self.elements.push(element);
        }
    }

    /// The element taking the row's input and focus: ES's rightmost one,
    /// the leftmost in a right-to-left row (Batocera, T3).
    fn value_element(&self) -> Option<&ComponentListElement> {
        if locale::is_rtl() {
            self.elements.first()
        } else {
            self.elements.last()
        }
    }

    /// `makeAcceptInputHandler`: utility method for making an input handler
    /// for "when the users presses A on this, do func."
    pub fn make_accept_input_handler(&mut self, func: impl Fn() + 'static) {
        self.make_accept_input_handler_ex(func, false);
    }

    /// `makeAcceptInputHandler(func, onButtonRelease)` (Batocera): with
    /// `on_button_release`, `func` runs when A is released instead of
    /// pressed.
    pub fn make_accept_input_handler_ex(
        &mut self,
        func: impl Fn() + 'static,
        on_button_release: bool,
    ) {
        self.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
            if config.is_mapped_to(crate::core::input_config::button_ok(), input)
                && (if on_button_release {
                    input.value == 0
                } else {
                    input.value != 0
                })
            {
                func();
                return true;
            }
            false
        }));
    }
}

/// A group header (Batocera's `ComponentList::addGroup` text): a label in
/// the menu theme's group font and color, inset by half the row padding on
/// each side, over a background spanning the whole row.
pub struct GroupHeaderComponent {
    base: GuiComponentBase,
    text: TextComponent,
    background_color: u32,
}

impl GroupHeaderComponent {
    /// The header of `label`, styled by the current menu theme.
    pub fn new(label: &str) -> Self {
        let theme = menu_theme();
        let mut text = TextComponent::with_text(
            label,
            theme.group_font(),
            theme.group.color,
            // Batocera (T3): a left-aligned group goes right in RTL
            if theme.group.alignment == Alignment::Left {
                Alignment::start()
            } else {
                theme.group.alignment
            },
        );
        text.set_line_spacing(theme.group.line_spacing);

        let mut header = Self {
            base: GuiComponentBase::new(),
            text,
            background_color: theme.group.background_color,
        };
        // the text's own size, plus the padding
        let size = header.text.get_size();
        header.set_size(size.x + TOTAL_HORIZONTAL_PADDING_PX as f32, size.y);
        header
    }

    /// The label.
    #[cfg(test)]
    pub fn text(&self) -> &str {
        self.text.text()
    }
}

impl GuiComponent for GroupHeaderComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let size = self.base.size();
        let pad = (TOTAL_HORIZONTAL_PADDING_PX / 2) as f32;
        self.text.set_position(pad, 0.0, 0.0);
        self.text.set_size((size.x - 2.0 * pad).max(0.0), size.y);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        let size = self.base.size();
        if self.background_color != 0 {
            renderer::set_matrix(&trans);
            renderer::draw_rect(
                0.0,
                0.0,
                size.x,
                size.y,
                self.background_color,
                self.background_color,
            );
        }
        self.text.render(&trans);
    }

    fn get_value(&self) -> String {
        self.text.text().to_owned()
    }
}

thread_local! {
    /// Row element → the list it was added to: ES's `mParent` of row
    /// elements (see [`notify_parent_size_changed`]).
    static ROW_PARENTS: RefCell<HashMap<ComponentId, Weak<RefCell<ComponentList>>>> =
        RefCell::new(HashMap::new());
}

/// `if(mParent) mParent->onSizeChanged();` for a component that may be a
/// row element of a `ComponentList` (the only parent ES gives
/// `OptionListComponent` and `DateTimeEditComponent`).
///
/// The caller is always borrowed (it calls this from its own methods) and
/// the list's `onSizeChanged` reads every element's size, so the call is
/// queued with [`window::defer`]: it runs right after the current event,
/// before anything is drawn.
pub fn notify_parent_size_changed(child: ComponentId) {
    let Some(parent) = ROW_PARENTS.with(|p| p.borrow().get(&child).cloned()) else {
        return;
    };
    if parent.strong_count() == 0 {
        return;
    }
    window::defer(move || {
        if let Some(list) = parent.upgrade() {
            list.borrow_mut().on_size_changed();
        }
    });
}

/// The colors Batocera's `ComponentList::render` reads from a `batocera`
/// menu theme (taken when the list is built).
#[derive(Debug, Clone, Copy)]
struct ListTheme {
    selector_color: u32,
    selector_gradient_color: u32,
    selector_gradient_horizontal: bool,
    selected_color: u32,
    background_color: u32,
    separator_color: u32,
    text_color: u32,
    group_color: u32,
    group_separator_color: u32,
}

/// `color` with its alpha scaled by `opacity` (0 to 1), as Batocera's
/// `color & 0xFFFFFF00 | (unsigned char)((color & 0xFF) * opacity)`.
fn alpha_scaled(color: u32, opacity: f32) -> u32 {
    (color & 0xFFFFFF00) | u32::from(((color & 0xFF) as f32 * opacity) as u8)
}

/// `class ComponentList : public IList<ComponentListRow, void*>` (Batocera:
/// `IList<ComponentListRow, std::string>`, the row's user data).
pub struct ComponentList {
    base: GuiComponentBase,
    list: IList<ComponentListRow, String>,

    focused: bool,

    selector_bar_offset: f32,
    camera_offset: f32,

    cursor_changed_callback: Option<CursorChangedCallback>,

    /// `mUpdateType` (Batocera).
    update_type: UpdateType,
    /// `mScrollbar` (Batocera), only when the menu theme has one.
    scrollbar: Option<Box<ScrollbarComponent>>,
    /// `mReadOnly` (Batocera).
    read_only: bool,
    /// `mOldCursor` (Batocera): the row the screen reader said last.
    old_cursor: i32,
    /// The menu theme's `Group.separatorColor` when the list was built.
    group_separator_color: u32,
    /// Batocera's drawing with a `batocera` menu theme (`None`: ES's).
    themed: Option<ListTheme>,

    self_weak: Weak<RefCell<ComponentList>>,
    /// Batocera's mouse (I8): the hover row and a press.
    mouse: mouse::ListMouse,
}

impl ComponentList {
    /// `ComponentList(window)`, shared (see the module docs).
    pub fn new() -> Rc<RefCell<Self>> {
        let theme = menu_theme();
        // mScrollbar.loadFromMenuTheme()
        let scrollbar = ScrollbarComponent::from_menu_theme(&theme).map(Box::new);
        let group_separator_color = theme.group.separator_color;
        let themed = theme.themed.then(|| ListTheme {
            selector_color: theme.text_selector_color,
            selector_gradient_color: theme.text_selector_gradient_color,
            selector_gradient_horizontal: theme.text_selector_gradient_horizontal,
            selected_color: theme.text_selected_color,
            background_color: theme.background_color,
            separator_color: theme.text_separator_color,
            text_color: theme.text_color,
            group_color: theme.group.color,
            group_separator_color,
        });
        Rc::new_cyclic(|self_weak| {
            RefCell::new(Self {
                base: GuiComponentBase::new(),
                list: IList::new(&LIST_SCROLL_STYLE_SLOW, ListLoopType::NeverLoop),
                focused: false,
                selector_bar_offset: 0.0,
                camera_offset: 0.0,
                cursor_changed_callback: None,
                update_type: UpdateType::default(),
                scrollbar,
                read_only: false,
                old_cursor: -1,
                group_separator_color,
                themed,
                self_weak: self_weak.clone(),
                mouse: mouse::ListMouse::default(),
            })
        })
    }

    /// `addRow(row, setCursorHere = false)`.
    pub fn add_row(&mut self, row: &ComponentListRow, set_cursor_here: bool) {
        self.add_row_ex(row, set_cursor_here, true, "");
    }

    /// `addRow(row, setCursorHere, updateSize, userData)` (Batocera).
    /// Without `update_size`, the row is laid out by the next size change
    /// (a GUI adding many rows, then sizing the list once).
    pub fn add_row_ex(
        &mut self,
        row: &ComponentListRow,
        mut set_cursor_here: bool,
        update_size: bool,
        user_data: &str,
    ) {
        let e = Entry {
            name: String::new(),
            object: user_data.to_owned(),
            data: row.clone(),
        };

        self.add(e);

        for el in &row.elements {
            let id = el.component.borrow().id();
            ROW_PARENTS.with(|p| p.borrow_mut().insert(id, self.self_weak.clone()));
            self.base.add_child(el.component.clone());
        }

        let last = self.list.entries.len() - 1;
        if update_size {
            self.update_element_size(last);
            self.update_element_position(last, None);
        }

        // Fix group initial cursor position
        if self.list.cursor == 0
            && self.list.entries.len() == 2
            && !self.list.entries[0].data.selectable
        {
            set_cursor_here = true;
        }

        if set_cursor_here {
            self.list.cursor = last as i32;
            self.on_cursor_changed(CursorState::Stopped);
        }
    }

    /// `addGroup(label, forceVisible = false)` (Batocera): a group header
    /// row, which the cursor skips. Batocera only shows them when the menu
    /// theme styles groups, or with `force_visible`.
    pub fn add_group(&mut self, label: &str, force_visible: bool) {
        if !force_visible && !menu_theme().group.visible {
            return;
        }

        let mut row = ComponentListRow::new();
        row.add_element(
            gui_component::make(GroupHeaderComponent::new(label)),
            true,
            true,
        );
        row.selectable = false;
        row.group = true;
        self.add_row(&row, false);
    }

    /// Takes the components of `row` out of the list (Batocera keeps them
    /// as children of the list when it erases or clears rows).
    fn release_row_children(&mut self, row: &ComponentListRow) {
        for el in &row.elements {
            let id = el.component.borrow().id();
            let _ = ROW_PARENTS.try_with(|p| p.borrow_mut().remove(&id));
            self.base.remove_child(&el.component);
        }
    }

    /// `removeLastRowIfGroup` (Batocera): drops a trailing group header
    /// (a group left without rows).
    pub fn remove_last_row_if_group(&mut self) {
        let Some(last) = self.list.entries.last() else {
            return;
        };

        if last.data.group {
            let entry = self.list.entries.pop().expect("a last row");
            // Batocera bug fixed: the header stayed a child of the list.
            self.release_row_children(&entry.data);
        }
    }

    /// `clear` (Batocera's, through `MenuComponent::clear`): removes every
    /// row. (`IListComponent::clear` stays ES's `IList::clear`, which keeps
    /// the row components as children.)
    pub fn clear_rows(&mut self) {
        let entries = std::mem::take(&mut self.list.entries);
        // Batocera bug fixed: the row components stayed children of the
        // list (a file browser leaked every folder it showed).
        for e in &entries {
            self.release_row_children(&e.data);
        }
        IListComponent::clear(self);
    }

    /// `remove(userData)` (Batocera): removes the first row added with
    /// `user_data`. Returns whether there was one.
    pub fn remove_row(&mut self, user_data: &str) -> bool {
        let Some(i) = self.list.entries.iter().position(|e| e.object == user_data) else {
            return false;
        };
        let row = self.list.entries[i].data.clone();
        self.remove_at(i);
        self.release_row_children(&row);
        self.on_size_changed();
        true
    }

    /// `setCursorIndex(index, force = false)` (Batocera): moves the cursor
    /// to the row `index`, or the next selectable row below it.
    pub fn set_cursor_to_row(&mut self, index: i32, force: bool) {
        if self.list.cursor == index && !force {
            return;
        }

        if index >= 0 && index < self.list.size() {
            self.list.cursor = self.on_before_scroll(index, 1);

            self.list_input(0);
            self.on_cursor_changed(CursorState::Stopped);
        }
    }

    /// `getSelectedUserData` (Batocera).
    pub fn get_selected_user_data(&self) -> String {
        let cursor = self.list.cursor;
        if cursor >= 0 && cursor < self.list.size() {
            return self.list.entries[cursor as usize].object.clone();
        }

        String::new()
    }

    /// `setUpdateType` (Batocera).
    pub fn set_update_type(&mut self, update_type: UpdateType) {
        self.update_type = update_type;
    }

    /// `mUpdateType`.
    #[cfg(test)]
    pub fn update_type(&self) -> UpdateType {
        self.update_type
    }

    /// `setReadOnly` (Batocera): no selector bar, no input.
    #[cfg(test)]
    pub fn set_read_only(&mut self, value: bool) {
        self.read_only = value;
    }

    /// `saySelectedLine` (Batocera, T1): the screen reader says the
    /// selected row, its label first, then its value, appended.
    pub fn say_selected_line(&mut self) {
        if self.read_only {
            return;
        }
        let Some(entry) = usize::try_from(self.list.cursor)
            .ok()
            .and_then(|i| self.list.entries.get(i))
        else {
            return;
        };
        self.old_cursor = self.list.cursor;
        let mut texts: Vec<String> = entry
            .data
            .elements
            .iter()
            .filter_map(|e| e.component.try_borrow().ok()?.speech_text())
            .collect();
        // Batocera bug fixed: a mirrored (right-to-left) row was said value
        // first
        if locale::is_rtl() {
            texts.reverse();
        }
        // Batocera bug fixed: a multi-select list's values interrupted the
        // row's label; they are appended like any value
        for (n, text) in texts.iter().enumerate() {
            text_to_speech::say(text, n > 0);
        }
    }

    /// `mScrollbar`, when the menu theme has one.
    #[cfg(test)]
    pub fn scrollbar(&self) -> Option<&ScrollbarComponent> {
        self.scrollbar.as_deref()
    }

    /// `moveCursor`.
    pub fn move_cursor(&mut self, amt: i32) -> bool {
        let ret = self.list_input(amt);
        self.list_input(0);
        ret
    }

    /// `getCursorId`.
    pub fn get_cursor_id(&self) -> i32 {
        self.list.cursor
    }

    /// `getTotalRowHeight`.
    pub fn get_total_row_height(&self) -> f32 {
        let mut height = 0.0;
        for e in &self.list.entries {
            height += row_height(&e.data);
        }

        height
    }

    /// `getRowHeight(int row)`.
    pub fn get_row_height(&self, row: i32) -> f32 {
        row_height(&self.list.entries[row as usize].data)
    }

    /// `setCursorChangedCallback`.
    pub fn set_cursor_changed_callback(&mut self, callback: Option<CursorChangedCallback>) {
        self.cursor_changed_callback = callback;
    }

    /// `getCursorChangedCallback`.
    #[cfg(test)]
    pub fn get_cursor_changed_callback(&self) -> Option<&CursorChangedCallback> {
        self.cursor_changed_callback.as_ref()
    }

    /// `onBeforeScroll` (Batocera): the cursor skips the rows that cannot
    /// be selected, in the direction of the move; it stays where it is if
    /// there is no selectable row that way.
    fn on_before_scroll(&self, mut cursor: i32, direction: i32) -> i32 {
        let looped = cursor;
        let size = self.list.size();
        while cursor >= 0 && cursor < size && !self.list.entries[cursor as usize].data.selectable {
            cursor += direction;
            if cursor == looped || cursor < 0 || cursor >= size {
                return self.list.cursor;
            }
        }

        cursor
    }

    /// `updateCameraOffset`.
    fn update_camera_offset(&mut self) {
        // move the camera to scroll
        let size = self.base.size();
        let total_height = self.get_total_row_height();
        if total_height > size.y && (self.list.cursor as usize) < self.list.entries.len() {
            let target = self.selector_bar_offset
                + row_height(&self.list.entries[self.list.cursor as usize].data) / 2.0
                - (size.y / 2.0);

            // clamp it
            self.camera_offset = 0.0;
            let mut i = 0;
            while self.camera_offset < target && i < self.list.entries.len() {
                self.camera_offset += row_height(&self.list.entries[i].data);
                i += 1;
            }

            if self.camera_offset < 0.0 {
                self.camera_offset = 0.0;
            } else if self.camera_offset + size.y > total_height {
                self.camera_offset = total_height - size.y;
            }
        } else {
            self.camera_offset = 0.0;
        }
    }

    /// `updateElementPosition`: ES finds the row by address; here by index.
    /// Batocera passes the row's offset when it is known (`y_offset`),
    /// which makes laying out the whole list linear instead of quadratic.
    fn update_element_position(&self, row: usize, y_offset: Option<f32>) {
        let y_offset = y_offset.unwrap_or_else(|| {
            let mut y_offset = 0.0;
            for e in &self.list.entries[..row] {
                y_offset += row_height(&e.data);
            }
            y_offset
        });

        // assumes updateElementSize has already been called
        let row = &self.list.entries[row].data;
        let row_height = row_height(row);

        let mut x = if row.selectable {
            (TOTAL_HORIZONTAL_PADDING_PX / 2) as f32
        } else {
            0.0
        };
        for el in &row.elements {
            let mut comp = el.component.borrow_mut();

            // center vertically
            let comp_size = comp.get_size();
            comp.set_position(x, (row_height - comp_size.y) / 2.0 + y_offset, 0.0);
            x += comp_size.x;
        }
    }

    /// `updateElementSize`.
    fn update_element_size(&self, row: usize) {
        let row = &self.list.entries[row].data;
        let mut width = self.base.size().x
            - if row.selectable {
                TOTAL_HORIZONTAL_PADDING_PX as f32
            } else {
                0.0
            };
        let mut resize_count = 0usize;

        for el in &row.elements {
            if el.resize_width {
                resize_count += 1;
            } else {
                width -= el.component.borrow().get_size().x;
            }
        }

        // redistribute the "unused" width equally among the components with resize_width set to true
        width /= resize_count as f32;
        for el in row.elements.iter().filter(|el| el.resize_width) {
            let mut c = el.component.borrow_mut();
            let h = c.get_size().y;
            c.set_size(width, h);
        }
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

    /// `mFocused`.
    #[cfg(test)]
    pub fn is_focused(&self) -> bool {
        self.focused
    }
}

impl ComponentList {
    /// Batocera's `ComponentList::render`, with a `batocera` menu theme:
    /// the selector bar in the selector colors (a gradient) under the
    /// selected row, every element of the visible rows recolored
    /// (`setColor`: the group color for group headers, the selected color
    /// on the selected row, the text color elsewhere; a change only when
    /// the color changes), the texts drawn after the other elements, and
    /// the separators in the theme's separator colors (none when they are
    /// transparent).
    ///
    /// Lean: Batocera collects the texts and the row heights in vectors
    /// each frame; here the visible rows are walked twice, then once more
    /// for the separators, and nothing is allocated. Rows past the list's
    /// bottom are not walked (Batocera stops there too).
    fn render_themed(&mut self, parent_trans: &Transform, t: ListTheme) {
        let opacity = f32::from(self.get_opacity()) / 255.0;
        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();

        // clip everything to be inside our bounds
        let dim = trans * Vec3::new(size.x, size.y, 0.0) - trans.translation();
        renderer::push_clip_rect(
            Vec2i::new(trans.translation().x as i32, trans.translation().y as i32),
            Vec2i::new(math::round(dim.x) as i32, math::round(dim.y + 1.0) as i32),
        );

        // scroll the camera
        let camera = self.camera_offset;
        trans.translate(Vec3::new(0.0, -math::round(camera), 0.0));

        let cursor = self.list.cursor as usize;
        let selector_shown = !self.read_only
            && self.focused
            && cursor < self.list.entries.len()
            && self.list.entries[cursor].data.selectable;
        let is_text = |c: &ComponentRef| c.borrow().as_any().is::<TextComponent>();

        // the rows, the texts last
        let mut visible: Option<(usize, usize)> = None;
        let mut y = 0.0;
        for (i, entry) in self.list.entries.iter().enumerate() {
            let height = row_height(&entry.data);
            if y - camera + height >= 0.0 {
                let selected = selector_shown && i == cursor;
                if selected
                    && t.selector_color != t.background_color
                    && t.selector_color & 0xFF != 0
                {
                    renderer::set_matrix(&trans);
                    renderer::draw_rect_ex(
                        0.0,
                        self.selector_bar_offset,
                        size.x,
                        height,
                        alpha_scaled(t.selector_color, opacity),
                        alpha_scaled(t.selector_gradient_color, opacity),
                        t.selector_gradient_horizontal,
                        Blend::SrcAlpha,
                        Blend::OneMinusSrcAlpha,
                    );
                }
                // Batocera (I8): the row under the mouse
                if !self.read_only && i as i32 == self.mouse.hot_row {
                    let hot = |c: u32| alpha_scaled(c, opacity * HOT_ROW_OPACITY);
                    renderer::set_matrix(&trans);
                    renderer::draw_rect_ex(
                        0.0,
                        y,
                        size.x,
                        height,
                        hot(t.selector_color),
                        hot(t.selector_gradient_color),
                        t.selector_gradient_horizontal,
                        Blend::SrcAlpha,
                        Blend::OneMinusSrcAlpha,
                    );
                }
                // Batocera's Ctrl-M view (I15): the hovered row's texts in
                // yellow
                let color = if !self.read_only
                    && i as i32 == self.mouse.hot_row
                    && crate::core::mouse::debug_mouse()
                {
                    0xFFFF_00FF
                } else if entry.data.group {
                    t.group_color
                } else if selected {
                    t.selected_color
                } else {
                    t.text_color
                };
                for el in &entry.data.elements {
                    el.component.borrow_mut().set_menu_color(color);
                    if !is_text(&el.component) {
                        el.component.borrow_mut().render(&trans);
                    }
                }
                visible = Some((visible.map_or(i, |v| v.0), i));
            }
            y += height;
            if y - camera > size.y {
                break;
            }
        }
        if let Some((first, last)) = visible {
            for entry in &self.list.entries[first..=last] {
                for el in &entry.data.elements {
                    if is_text(&el.component) {
                        el.component.borrow_mut().render(&trans);
                    }
                }
            }
        }

        // draw separators
        let separator = t.separator_color;
        let group_separator = t.group_separator_color;
        if separator != 0 || group_separator != 0 {
            renderer::set_matrix(&trans);
            let mut prev_is_group = false;
            let mut y = 0.0;
            for entry in &self.list.entries {
                let height = row_height(&entry.data);
                if y - camera + height >= 0.0 {
                    if prev_is_group && group_separator != separator {
                        let c = alpha_scaled(group_separator, opacity);
                        renderer::draw_rect(0.0, y - 2.0, size.x, 1.0, c, c);
                    } else if separator != 0 {
                        let c = alpha_scaled(separator, opacity);
                        renderer::draw_rect(0.0, y, size.x, 1.0, c, c);
                    }
                }
                y += height;
                if y - camera > size.y {
                    break;
                }
                prev_is_group = entry.data.group;
            }
            let c = alpha_scaled(separator, opacity);
            renderer::draw_rect(0.0, y, size.x, 1.0, c, c);
        }

        renderer::pop_clip_rect();

        if let Some(mut scrollbar) = self.scrollbar.take() {
            let total_height = self.get_total_row_height();
            scrollbar.set_container_bounds(self.base.position, size, true);
            scrollbar.set_range(0.0, total_height, size.y);
            scrollbar.set_scroll_position(self.camera_offset);
            scrollbar.render(parent_trans);
            self.scrollbar = Some(scrollbar);
        }
    }
}

/// `getRowHeight(const ComponentListRow&)`: returns the highest component
/// height found in the row.
/// The opacity of the mouse hover row (Batocera's `hotOpacity`), relative
/// to the selector's.
const HOT_ROW_OPACITY: f32 = 0.1;

fn row_height(row: &ComponentListRow) -> f32 {
    let mut height = 0.0;
    for el in &row.elements {
        let h = el.component.borrow().get_size().y;
        if h > height {
            height = h;
        }
    }

    height
}

impl Drop for ComponentList {
    fn drop(&mut self) {
        // forget the elements' parent (the list is gone)
        let _ = ROW_PARENTS.try_with(|p| p.borrow_mut().retain(|_, w| w.strong_count() > 0));
    }
}

impl IListComponent for ComponentList {
    type EntryData = ComponentListRow;
    type UserData = String;

    fn ilist(&self) -> &IList<ComponentListRow, String> {
        &self.list
    }
    fn ilist_mut(&mut self) -> &mut IList<ComponentListRow, String> {
        &mut self.list
    }

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self, state: CursorState) {
        if let Some(scrollbar) = &mut self.scrollbar {
            scrollbar.on_cursor_changed();
        }

        // update the selector bar position
        // in the future this might be animated
        self.selector_bar_offset = 0.0;
        for i in 0..self.list.cursor as usize {
            self.selector_bar_offset += row_height(&self.list.entries[i].data);
        }

        self.update_camera_offset();

        // this is terribly inefficient but we don't know what we came from so...
        if self.size() != 0 && (self.list.cursor as usize) < self.list.entries.len() {
            for e in &self.list.entries {
                if e.data.focus_all_elements {
                    for el in &e.data.elements {
                        el.component.borrow_mut().on_focus_lost();
                    }
                } else if let Some(last) = e.data.value_element() {
                    last.component.borrow_mut().on_focus_lost();
                }
            }

            let row = &self.list.entries[self.list.cursor as usize].data;
            if row.focus_all_elements {
                for el in &row.elements {
                    el.component.borrow_mut().on_focus_gained();
                }
            } else if let Some(last) = row.value_element() {
                last.component.borrow_mut().on_focus_gained();
            }
        }

        if let Some(cb) = self.cursor_changed_callback.clone() {
            cb(state);
        }

        self.update_help_prompts();

        // Batocera (T1): the screen reader says the row the cursor stops on
        if text_to_speech::is_enabled()
            && state == CursorState::Stopped
            && self.old_cursor != self.list.cursor
        {
            self.say_selected_line();
        }
    }

    /// `IList::scroll`, with Batocera's `onBeforeScroll` hook: the cursor
    /// skips unselectable rows. A list made of ES's rows (all selectable)
    /// scrolls exactly as ES's.
    fn scroll(&mut self, amt: i32) {
        let l = &mut self.list;
        if l.scroll_velocity == 0 || l.size() < 2 {
            return;
        }

        let mut cursor = l.cursor + amt;
        let abs_amt = if amt < 0 { -amt } else { amt };

        // stop at the end if we've been holding down the button for a long time or
        // we're scrolling faster than one item at a time (e.g. page up/down)
        // otherwise, loop around
        if (l.loop_type == ListLoopType::PauseAtEnd && (l.scroll_tier > 0 || abs_amt > 1))
            || l.loop_type == ListLoopType::NeverLoop
        {
            if cursor < 0 {
                cursor = 0;
                l.scroll_velocity = 0;
                l.scroll_tier = 0;
            } else if cursor >= l.size() {
                cursor = l.size() - 1;
                l.scroll_velocity = 0;
                l.scroll_tier = 0;
            }
        } else {
            while cursor < 0 {
                cursor += l.size();
            }
            while cursor >= l.size() {
                cursor -= l.size();
            }
        }

        if amt != 0 {
            cursor = self.on_before_scroll(cursor, if amt > 0 { 1 } else { -1 });
        }

        if cursor != self.list.cursor {
            self.on_scroll(abs_amt);
        }

        let l = &mut self.list;
        l.cursor = cursor;
        let state = if l.scroll_tier > 0 {
            CursorState::Scrolling
        } else {
            CursorState::Stopped
        };
        self.on_cursor_changed(state);
    }
}

impl GuiComponent for ComponentList {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        let mut y_offset = 0.0;
        for i in 0..self.list.entries.len() {
            self.update_element_size(i);
            self.update_element_position(i, Some(y_offset));
            y_offset += row_height(&self.list.entries[i].data);
        }

        self.update_camera_offset();
    }

    // Batocera: the mouse (I8), see `mouse`
    fn hit_test(
        &mut self,
        x: i32,
        y: i32,
        parent_trans: &Transform,
        hits: &mut crate::core::mouse::HitTest,
    ) -> bool {
        self.mouse_hit_test(x, y, parent_trans, hits)
    }
    fn on_mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> Option<bool> {
        Some(self.mouse_click(button, pressed, x, y))
    }
    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.mouse_move(x, y);
    }
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.mouse_wheel(delta)
    }

    fn on_focus_lost(&mut self) {
        self.focused = false;
    }

    fn on_focus_gained(&mut self) {
        self.focused = true;
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if self.read_only || self.size() == 0 {
            return false;
        }

        // give it to the current row's input handler
        let row = &self.list.entries[self.list.cursor as usize].data;
        if let Some(handler) = row.input_handler.clone() {
            if handler(config, input) {
                return true;
            }
        } else {
            // no input handler assigned, do the default, which is to give it to the rightmost element in the row
            if let Some(last) = row.value_element()
                && last.component.borrow_mut().input(config, input)
            {
                return true;
            }
        }

        // input handler didn't consume the input - try to scroll
        if config.is_mapped_like("up", input) {
            return self.list_input(if input.value != 0 { -1 } else { 0 });
        } else if config.is_mapped_like("down", input) {
            return self.list_input(if input.value != 0 { 1 } else { 0 });
        } else if config.is_mapped_like("leftshoulder", input) {
            return self.list_input(if input.value != 0 { -6 } else { 0 });
        } else if config.is_mapped_like("rightshoulder", input) {
            return self.list_input(if input.value != 0 { 6 } else { 0 });
        }

        false
    }

    fn update(&mut self, delta_time: i32) {
        if let Some(scrollbar) = &mut self.scrollbar {
            scrollbar.update(delta_time);
        }

        self.list_update(delta_time);

        if self.size() != 0 {
            match self.update_type {
                UpdateType::Always => {
                    for e in &self.list.entries {
                        for el in &e.data.elements {
                            el.component.borrow_mut().update(delta_time);
                        }
                    }
                }
                UpdateType::WhenSelected => {
                    // update our currently selected row
                    for el in &self.list.entries[self.list.cursor as usize].data.elements {
                        el.component.borrow_mut().update(delta_time);
                    }
                }
                UpdateType::Never => {}
            }
        }
    }

    /// ES quirk: ignores `isVisible()` (like ES's override).
    fn render(&mut self, parent_trans: &Transform) {
        if self.size() == 0 {
            return;
        }
        if let Some(theme) = self.themed {
            self.render_themed(parent_trans, theme);
            return;
        }

        let mut trans = *parent_trans * self.get_transform();
        let size = self.base.size();

        // clip everything to be inside our bounds
        let dim = trans * Vec3::new(size.x, size.y, 0.0) - trans.translation();
        renderer::push_clip_rect(
            Vec2i::new(trans.translation().x as i32, trans.translation().y as i32),
            Vec2i::new(math::round(dim.x) as i32, math::round(dim.y + 1.0) as i32),
        );

        // scroll the camera
        let camera = math::round(self.camera_offset);
        trans.translate(Vec3::new(0.0, -camera, 0.0));

        // The clip rectangle is one screen pixel taller than the list, and
        // ES's coordinates are rounded: a row is skipped only when it lies
        // entirely beyond that, so nothing that was drawn disappears.
        let scale_y = trans.m[5].abs().max(0.01);
        let margin = 1.0 / scale_y + 1.0;
        let is_visible = |top: f32, height: f32| -> bool {
            top + height - camera >= -margin && top - camera <= size.y + margin
        };

        // draw our entries
        // (ES collects the skipped elements in `drawAfterCursor`; they are
        // the cursor row's elements without invert_when_selected, rendered
        // again below in the same order.)
        let cursor = self.list.cursor as usize;
        let selector_shown = !self.read_only
            && self.focused
            && cursor < self.list.entries.len()
            && self.list.entries[cursor].data.selectable;
        let mut draw_after_cursor = false;
        // MiSTerStation: this pass also finds the rows whose separator is
        // drawn (the first one, its top, the last one) and the total
        // height, so that the separator pass and the scrollbar don't walk
        // every row again (ES walks them three times per frame, a file
        // browser has thousands); same additions in the same order, so
        // the same positions
        let separator_is_visible = |y: f32| is_visible(y, 1.0) || is_visible(y - 2.0, 1.0);
        let mut separator_rows: Option<(usize, f32, usize)> = None;
        let mut y = 0.0;
        for (i, entry) in self.list.entries.iter().enumerate() {
            let height = row_height(&entry.data);
            if is_visible(y, height) {
                let draw_all = !selector_shown || i != cursor;
                for el in &entry.data.elements {
                    if draw_all || el.invert_when_selected {
                        el.component.borrow_mut().render(&trans);
                    } else {
                        draw_after_cursor = true;
                    }
                }
            }
            if separator_is_visible(y) {
                match &mut separator_rows {
                    Some((_, _, last)) => *last = i,
                    None => separator_rows = Some((i, y, i)),
                }
            }
            y += height;
        }
        let total_height = y;

        // custom rendering
        renderer::set_matrix(&trans);

        // draw selector bar
        if selector_shown {
            // inversion: src * (1 - dst) + dst * 0 = where src = 1
            // need a function that goes roughly 0x777777 -> 0xFFFFFF
            // and 0xFFFFFF -> 0x777777
            // (1 - dst) + 0x77

            let selected_row_height = row_height(&self.list.entries[cursor].data);
            let y = self.selector_bar_offset;
            renderer::draw_rect_ex(
                0.0,
                y,
                size.x,
                selected_row_height,
                0xFFFFFFFF,
                0xFFFFFFFF,
                false,
                Blend::OneMinusDstColor,
                Blend::Zero,
            );
            renderer::draw_rect_ex(
                0.0,
                y,
                size.x,
                selected_row_height,
                0x777777FF,
                0x777777FF,
                false,
                Blend::One,
                Blend::One,
            );

            // hack to draw 2px dark on left/right of the bar
            renderer::draw_rect(0.0, y, 2.0, selected_row_height, 0x878787FF, 0x878787FF);
            renderer::draw_rect(
                size.x - 2.0,
                y,
                2.0,
                selected_row_height,
                0x878787FF,
                0x878787FF,
            );

            if draw_after_cursor {
                for el in &self.list.entries[cursor].data.elements {
                    if !el.invert_when_selected {
                        el.component.borrow_mut().render(&trans);
                    }
                }

                // reset matrix if one of these components changed it
                renderer::set_matrix(&trans);
            }
        }

        // draw separators
        // (Batocera: below a group header, the menu theme's group
        // separator color, 2 px higher, when it differs from the text
        // one; with the default menu theme, ES's line.)
        let group_separator = self.group_separator_color;
        if let Some((first, first_y, last)) = separator_rows {
            let mut prev_is_group = first > 0 && self.list.entries[first - 1].data.group;
            let mut y = first_y;
            for e in &self.list.entries[first..=last] {
                if separator_is_visible(y) {
                    if prev_is_group && group_separator != SEPARATOR_COLOR {
                        renderer::draw_rect(
                            0.0,
                            y - 2.0,
                            size.x,
                            1.0,
                            group_separator,
                            group_separator,
                        );
                    } else {
                        renderer::draw_rect(0.0, y, size.x, 1.0, SEPARATOR_COLOR, SEPARATOR_COLOR);
                    }
                }
                y += row_height(&e.data);
                prev_is_group = e.data.group;
            }
        }
        renderer::draw_rect(
            0.0,
            total_height,
            size.x,
            1.0,
            SEPARATOR_COLOR,
            SEPARATOR_COLOR,
        );

        renderer::pop_clip_rect();

        if let Some(mut scrollbar) = self.scrollbar.take() {
            scrollbar.set_container_bounds(self.base.position, size, true);
            scrollbar.set_range(0.0, total_height, size.y);
            scrollbar.set_scroll_position(self.camera_offset);
            scrollbar.render(parent_trans);
            self.scrollbar = Some(scrollbar);
        }
    }

    fn text_input(&mut self, text: &str) {
        if self.size() == 0 {
            return;
        }

        if let Some(last) = self.list.entries[self.list.cursor as usize]
            .data
            .elements
            .last()
        {
            last.component.borrow_mut().text_input(text);
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        if self.size() == 0 {
            return Vec::new();
        }

        let mut prompts = self.list.entries[self.list.cursor as usize]
            .data
            .elements
            .last()
            .map(|last| last.component.borrow_mut().get_help_prompts())
            .unwrap_or_default();

        if self.size() > 1 {
            let add_move_prompt = !prompts
                .iter()
                .any(|(button, _)| button == "up/down" || button == "up/down/left/right");

            if add_move_prompt {
                prompts.push(("up/down".to_owned(), "choose".to_owned()));
            }
        }

        prompts
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::core::backend::keycodes::{SDLK_DOWN, SDLK_PAGEDOWN, SDLK_UP, SDLK_a, SDLK_x};
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::gui_component::{self, BasicComponent};
    use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
    use crate::core::math::Vec2;

    #[derive(Default)]
    struct Probe {
        base: GuiComponentBase,
        focused: bool,
        inputs: i32,
        consume: bool,
        updates: i32,
        renders: Rc<Cell<i32>>,
        text: String,
        prompts: Vec<HelpPrompt>,
    }

    impl GuiComponent for Probe {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
        fn on_focus_gained(&mut self) {
            self.focused = true;
        }
        fn on_focus_lost(&mut self) {
            self.focused = false;
        }
        fn input(&mut self, _config: &InputConfig, _input: Input) -> bool {
            self.inputs += 1;
            self.consume
        }
        fn update(&mut self, _delta_time: i32) {
            self.updates += 1;
        }
        fn render(&mut self, _parent_trans: &Transform) {
            self.renders.set(self.renders.get() + 1);
        }
        fn text_input(&mut self, text: &str) {
            self.text.push_str(text);
        }
        fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
            self.prompts.clone()
        }
    }

    fn probe(w: f32, h: f32) -> Rc<RefCell<Probe>> {
        let p = gui_component::make(Probe::default());
        p.borrow_mut().set_size(w, h);
        p
    }

    fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in [
            ("a", SDLK_a),
            ("up", SDLK_UP),
            ("down", SDLK_DOWN),
            ("rightshoulder", SDLK_PAGEDOWN),
        ] {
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

    /// A list `w` wide and `h` high with rows of the given heights (one
    /// label resized to the width plus a fixed 30px probe each).
    fn list_with_rows(
        w: f32,
        h: f32,
        heights: &[f32],
    ) -> (Rc<RefCell<ComponentList>>, Vec<Rc<RefCell<Probe>>>) {
        let list = ComponentList::new();
        list.borrow_mut().set_size(w, h);
        let mut probes = Vec::new();
        for &rh in heights {
            let mut row = ComponentListRow::new();
            row.add_element(gui_component::make(BasicComponent::default()), true, true);
            let p = probe(30.0, rh);
            row.add_element(p.clone(), false, true);
            list.borrow_mut().add_row(&row, false);
            probes.push(p);
        }
        (list, probes)
    }

    #[test]
    fn elements_share_the_width_and_are_centered() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let list = ComponentList::new();
        list.borrow_mut().set_size(300.0, 200.0);
        let label = gui_component::make(BasicComponent::default());
        label.borrow_mut().set_size(0.0, 10.0);
        let label2 = gui_component::make(BasicComponent::default());
        let fixed = probe(40.0, 30.0);
        let mut row = ComponentListRow::new();
        row.add_element(label.clone(), true, true);
        row.add_element(label2.clone(), true, true);
        row.add_element(fixed.clone(), false, true);
        list.borrow_mut().add_row(&row, false);

        // (300 - 20 - 40) / 2 each
        assert_eq!(label.borrow().get_size(), Vec2::new(120.0, 10.0));
        assert_eq!(label2.borrow().get_size(), Vec2::new(120.0, 0.0));
        assert_eq!(label.borrow().get_position(), Vec3::new(10.0, 10.0, 0.0));
        assert_eq!(label2.borrow().get_position(), Vec3::new(130.0, 15.0, 0.0));
        assert_eq!(fixed.borrow().get_position(), Vec3::new(250.0, 0.0, 0.0));

        // second row below the first
        let p = probe(10.0, 20.0);
        let mut row = ComponentListRow::new();
        row.add_element(p.clone(), false, true);
        list.borrow_mut().add_row(&row, false);
        assert_eq!(p.borrow().get_position(), Vec3::new(10.0, 30.0, 0.0));
        assert_eq!(list.borrow().get_total_row_height(), 50.0);
        assert_eq!(list.borrow().get_row_height(1), 20.0);

        // resize: everything laid out again
        list.borrow_mut().set_size(200.0, 200.0);
        assert_eq!(label.borrow().get_size().x, 70.0);
        assert_eq!(list.borrow().base().get_child_count(), 4);
    }

    #[test]
    fn cursor_focus_selector_and_camera() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (list, probes) = list_with_rows(200.0, 100.0, &[40.0; 6]);
        let mut l = list.borrow_mut();
        assert_eq!(l.camera_offset(), 0.0);

        let states = Rc::new(RefCell::new(Vec::new()));
        let s = states.clone();
        l.set_cursor_changed_callback(Some(Rc::new(move |st| s.borrow_mut().push(st))));
        assert!(l.get_cursor_changed_callback().is_some());

        assert!(l.move_cursor(1));
        assert_eq!(l.get_cursor_id(), 1);
        assert_eq!(l.selector_bar_offset(), 40.0);
        // target = 40 + 20 - 50 = 10: the camera advances by whole rows
        assert_eq!(l.camera_offset(), 40.0);
        assert!(probes[1].borrow().focused);
        assert!(!probes[0].borrow().focused);
        assert_eq!(*states.borrow(), vec![CursorState::Stopped; 2]);

        l.move_cursor(3);
        assert_eq!(l.get_cursor_id(), 4);
        // target = 160 + 20 - 50 = 130 -> 160, clamped to 240 - 100
        assert_eq!(l.camera_offset(), 140.0);

        // never loops: clamps
        assert!(l.move_cursor(6));
        assert_eq!(l.get_cursor_id(), 5);
        assert!(!l.move_cursor(1));
        l.move_cursor(-12);
        assert_eq!(l.get_cursor_id(), 0);
        assert_eq!(l.camera_offset(), 0.0);

        // a list that fits never moves its camera
        drop(l);
        let (list, _) = list_with_rows(200.0, 300.0, &[40.0; 6]);
        list.borrow_mut().move_cursor(5);
        assert_eq!(list.borrow().camera_offset(), 0.0);

        // addRow(..., true) moves the cursor there
        let p = probe(10.0, 40.0);
        let mut row = ComponentListRow::new();
        row.add_element(p.clone(), false, true);
        list.borrow_mut().add_row(&row, true);
        assert_eq!(list.borrow().get_cursor_id(), 6);
        assert!(p.borrow().focused);
    }

    /// Batocera's mouse (I8): the hover row, a click selecting a row
    /// without scrolling and being OK on it, the wheel, a drag.
    #[test]
    fn the_mouse_hovers_clicks_scrolls_and_drags_rows() {
        let _home = crate::test_support::TempHome::new();
        test_util::screen();
        crate::core::mouse::test_util::init();
        let log = crate::core::mouse::test_util::push_input_log();
        let (list, _probes) = list_with_rows(200.0, 100.0, &[40.0; 6]);
        let list_ref: ComponentRef = list.clone();
        let hit = |y: i32| {
            let mut hits = crate::core::mouse::HitTest::new();
            crate::core::mouse::hit_test_child(&list_ref, 10, y, &Transform::IDENTITY, &mut hits);
        };
        hit(50);
        assert_eq!(list.borrow().mouse.hot_row, 1);
        hit(500);
        assert_eq!(list.borrow().mouse.hot_row, -1);

        // a press selects the row under the pointer, the camera stays
        hit(90);
        assert!(list.borrow_mut().mouse_click(1, true, 10, 90));
        assert_eq!(list.borrow().get_cursor_id(), 2);
        assert_eq!(list.borrow().camera_offset(), 0.0);
        // released on it: OK follows (deferred)
        assert!(list.borrow_mut().mouse_click(1, false, 10, 90));
        assert!(!crate::core::mouse::has_mouse_capture(list.borrow().id()));
        assert!(log.borrow().is_empty());
        window::flush_deferred();
        assert_eq!(*log.borrow(), ["1=a", "0=a"]);
        // other buttons are not the list's
        assert!(!list.borrow_mut().mouse_click(3, true, 10, 90));

        // the wheel: one row per notch, clamped
        assert!(list.borrow_mut().mouse_wheel(-1));
        assert_eq!(list.borrow().get_cursor_id(), 3);
        list.borrow_mut().mouse_wheel(10);
        assert_eq!(list.borrow().get_cursor_id(), 0);

        // a drag scrolls the rows, within the list
        list.borrow_mut().mouse_click(1, true, 10, 90);
        list.borrow_mut().mouse_move(10, 60);
        assert_eq!(list.borrow().camera_offset(), 30.0);
        list.borrow_mut().mouse_move(10, -500);
        assert_eq!(list.borrow().camera_offset(), 140.0);
        assert_eq!(list.borrow().mouse.hot_row, -1);
        list.borrow_mut().mouse_click(1, false, 10, -500);
        window::flush_deferred();
        // a press that dragged is no OK
        assert_eq!(*log.borrow(), ["1=a", "0=a"]);
        crate::core::mouse::test_util::deinit();
    }

    /// Owner's decision (2026-11-27), a deviation from Batocera: over the
    /// views a gun's shot that is on no selectable row is no list's (the
    /// menu's GUI confirms the selected row); on a row, and with no GUI
    /// over the views (the lists of a view are Batocera's), it is a
    /// mouse's.
    #[test]
    fn a_gun_shot_off_the_rows_is_no_list_s_only_in_a_menu() {
        use crate::core::mouse::as_gun_shot;
        let _home = crate::test_support::TempHome::new();
        test_util::screen();
        crate::core::mouse::test_util::init();
        let (list, _probes) = list_with_rows(200.0, 100.0, &[30.0; 2]);
        let list_ref: ComponentRef = list.clone();
        let hit = |y: i32| {
            let mut hits = crate::core::mouse::HitTest::new();
            crate::core::mouse::hit_test_child(&list_ref, 10, y, &Transform::IDENTITY, &mut hits);
        };
        let shot = |y: i32| -> (bool, bool) {
            hit(y);
            as_gun_shot(|| {
                let pressed = list.borrow_mut().mouse_click(1, true, 10, y);
                let released = list.borrow_mut().mouse_click(1, false, 10, y);
                (pressed, released)
            })
        };
        // the view alone: a mouse's click, taken wherever it is
        window::push_gui(gui_component::make(BasicComponent::default()));
        window::flush_deferred();
        assert_eq!(shot(90), (true, true));
        assert_eq!(shot(10), (true, true));
        window::flush_deferred();

        // a menu over it: only a row's shot is the list's
        window::push_gui(gui_component::make(BasicComponent::default()));
        window::flush_deferred();
        assert_eq!(shot(90), (false, false));
        assert!(!crate::core::mouse::has_mouse_capture(list.borrow().id()));
        assert_eq!(shot(10), (true, true));
        assert_eq!(list.borrow().get_cursor_id(), 0);
        // other buttons are not the list's, as before
        assert!(!as_gun_shot(|| list
            .borrow_mut()
            .mouse_click(3, true, 10, 10)));
        crate::core::mouse::test_util::deinit();
    }

    #[test]
    fn input_routing() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let (list, probes) = list_with_rows(200.0, 100.0, &[40.0; 3]);
        let mut l = list.borrow_mut();

        // no handler: the rightmost element gets the input first
        probes[0].borrow_mut().consume = true;
        assert!(l.input(&cfg, key(SDLK_DOWN, 1)));
        assert_eq!(l.get_cursor_id(), 0);
        probes[0].borrow_mut().consume = false;
        assert!(l.input(&cfg, key(SDLK_DOWN, 1)));
        assert_eq!(l.get_cursor_id(), 1);
        // the release goes to the new row's element
        assert!(!l.input(&cfg, key(SDLK_DOWN, 0)));
        assert_eq!(probes[0].borrow().inputs, 2);
        assert_eq!(probes[1].borrow().inputs, 1);
        // page down: +6 clamps
        assert!(l.input(&cfg, key(SDLK_PAGEDOWN, 1)));
        assert_eq!(l.get_cursor_id(), 2);
        l.input(&cfg, key(SDLK_PAGEDOWN, 0));
        assert!(!l.input(&cfg, key(SDLK_x, 1)));
        drop(l);

        // a row with a handler: the elements never see the input
        let pressed = Rc::new(Cell::new(0));
        let pr = pressed.clone();
        let p = probe(10.0, 10.0);
        let mut row = ComponentListRow::new();
        row.add_element(p.clone(), false, true);
        row.make_accept_input_handler(move || pr.set(pr.get() + 1));
        list.borrow_mut().add_row(&row, true);
        assert!(list.borrow_mut().input(&cfg, key(SDLK_a, 1)));
        assert!(!list.borrow_mut().input(&cfg, key(SDLK_a, 0)));
        assert_eq!(pressed.get(), 1);
        assert_eq!(p.borrow().inputs, 0);
        // up isn't consumed by the handler: the list scrolls
        assert!(list.borrow_mut().input(&cfg, key(SDLK_UP, 1)));
        assert_eq!(list.borrow().get_cursor_id(), 2);

        // empty list
        let empty = ComponentList::new();
        assert!(!empty.borrow_mut().input(&cfg, key(SDLK_DOWN, 1)));
        assert!(empty.borrow_mut().get_help_prompts().is_empty());
    }

    #[test]
    fn update_text_input_and_help_prompts() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (list, probes) = list_with_rows(200.0, 100.0, &[40.0; 2]);
        let mut l = list.borrow_mut();
        l.update(16);
        assert_eq!(
            (probes[0].borrow().updates, probes[1].borrow().updates),
            (1, 0)
        );
        l.text_input("é");
        assert_eq!(probes[0].borrow().text, "é");

        assert_eq!(
            l.get_help_prompts(),
            vec![("up/down".into(), "choose".into())]
        );
        probes[0].borrow_mut().prompts = vec![("up/down/left/right".into(), "move".into())];
        assert_eq!(
            l.get_help_prompts(),
            vec![("up/down/left/right".into(), "move".into())]
        );
        drop(l);
        let (single, _) = list_with_rows(200.0, 100.0, &[40.0]);
        assert!(single.borrow_mut().get_help_prompts().is_empty());
    }

    #[test]
    fn render_selector_bar_and_separators() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let list = ComponentList::new();
        let renders = Rc::new(Cell::new(0));
        let after = Rc::new(Cell::new(0));
        {
            let mut l = list.borrow_mut();
            l.set_position(100.0, 50.0, 0.0);
            l.set_size(200.0, 100.0);
            for i in 0..3 {
                let p = probe(30.0, 40.0);
                let mut row = ComponentListRow::new();
                if i == 0 {
                    p.borrow_mut().renders = after.clone();
                    row.add_element(p, false, false);
                } else {
                    p.borrow_mut().renders = renders.clone();
                    row.add_element(p, false, true);
                }
                l.add_row(&row, false);
            }
        }

        // unfocused: no selector bar, separators for 3 rows + bottom (the
        // bottom one, at y = 120, is clipped)
        list.borrow_mut().render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds.len(), 3);
        assert!(cmds.iter().all(|c| c.src == Blend::SrcAlpha));
        assert_eq!(cmds[0].clip, renderer::Rect::new(100, 50, 200, 101));
        assert_eq!((renders.get(), after.get()), (2, 1));

        list.borrow_mut().on_focus_gained();
        list.borrow_mut().render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // inverted bar, brighten, 2 side bars, separators
        assert_eq!(cmds.len(), 7);
        assert_eq!(
            (cmds[0].src, cmds[0].dst),
            (Blend::OneMinusDstColor, Blend::Zero)
        );
        assert_eq!(cmds[0].verts[0].col, 0xFFFFFFFF);
        assert_eq!((cmds[1].src, cmds[1].dst), (Blend::One, Blend::One));
        assert_eq!(cmds[1].verts[0].col, 0x777777FF);
        assert_eq!(cmds[2].verts[0].col, 0x878787FF);
        assert_eq!(cmds[2].verts[3].pos, Vec2::new(102.0, 90.0));
        assert_eq!(cmds[3].verts[0].pos, Vec2::new(298.0, 50.0));
        assert_eq!(cmds[4].verts[0].col, 0xC6C7C6FF);
        // the non-inverted element of the cursor row is drawn after the bar
        assert_eq!((renders.get(), after.get()), (4, 2));

        // camera: cursor on the last row scrolls the separators up
        list.borrow_mut().move_cursor(2);
        assert_eq!(list.borrow().camera_offset(), 20.0);
        list.borrow_mut().render(&Transform::IDENTITY);
        let cmds = rec.frame();
        assert_eq!(cmds[0].verts[0].pos, Vec2::new(100.0, 50.0 + 80.0 - 20.0));
    }

    /// With a `batocera` menu theme: Batocera's selector bar (a gradient in
    /// the selector colors), the rows recolored (the selected color on the
    /// selected row), the texts drawn after the other elements, and no
    /// separators when the theme's are transparent.
    #[test]
    fn batocera_theme_draws_batocera_selector_and_colors() {
        use crate::core::components::menu_theme::{MenuTheme, set_menu_theme};
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let mut theme = MenuTheme {
            themed: true,
            text_color: 0x969696FF,
            text_selected_color: 0xFFFFFFFF,
            text_selector_color: 0x2B5DAAFF,
            text_selector_gradient_color: 0x1E3E6EFF,
            text_selector_gradient_horizontal: false,
            text_separator_color: 0,
            background_color: 0x242424FF,
            ..MenuTheme::default()
        };
        theme.group.separator_color = 0;
        set_menu_theme(Some(theme));

        let list = ComponentList::new();
        let renders = Rc::new(Cell::new(0));
        let mut texts = Vec::new();
        {
            let mut l = list.borrow_mut();
            l.set_position(100.0, 50.0, 0.0);
            l.set_size(200.0, 400.0);
            for _ in 0..3 {
                let p = probe(30.0, 40.0);
                p.borrow_mut().renders = renders.clone();
                let text = gui_component::make(TextComponent::with_text(
                    "ROW",
                    menu_theme().text_font(),
                    0x969696FF,
                    Alignment::Left,
                ));
                let mut row = ComponentListRow::new();
                row.add_element(text.clone(), true, true);
                row.add_element(p, false, true);
                l.add_row(&row, false);
                texts.push(text);
            }
        }
        list.borrow_mut().on_focus_gained();
        list.borrow_mut().render(&Transform::IDENTITY);
        let cmds = rec.frame();
        // the bar first: left to right, the selector color to its end
        let bar = &cmds[0];
        assert!(bar.texture.is_none());
        assert_eq!(bar.verts[0].col, 0x2B5DAAFF);
        assert_eq!(bar.verts[1].col, 0x2B5DAAFF);
        assert_eq!(bar.verts[2].col, 0x1E3E6EFF);
        assert_eq!(bar.verts[0].pos, Vec2::new(100.0, 50.0));
        // the three visible rows' probes, then their texts: no separators
        assert_eq!(renders.get(), 3);
        let textured = cmds.iter().filter(|c| c.texture.is_some()).count();
        assert_eq!(textured, 3);
        assert!(cmds[1..].iter().all(|c| c.texture.is_some()));
        assert_eq!(texts[0].borrow().get_color(), 0xFFFFFFFF);
        assert_eq!(texts[1].borrow().get_color(), 0x969696FF);

        // the cursor moves: the colors follow
        list.borrow_mut().move_cursor(1);
        list.borrow_mut().render(&Transform::IDENTITY);
        rec.frame();
        assert_eq!(texts[0].borrow().get_color(), 0x969696FF);
        assert_eq!(texts[1].borrow().get_color(), 0xFFFFFFFF);
        set_menu_theme(None);
    }

    /// The separators drawn from the rows found by the render pass are
    /// ES's: the same commands as ES's separate pass over every row, at
    /// every camera position of a long list with group headers and rows
    /// of every height (zero, fractional).
    #[test]
    fn separators_match_the_pass_over_every_row() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let list = ComponentList::new();
        let heights = [40.0, 33.3, 0.0, 57.25, 1.5];
        {
            let mut l = list.borrow_mut();
            l.set_position(100.0, 50.5, 0.0);
            l.set_size(400.0, 300.0);
            l.group_separator_color = 0x123456FF;
            for i in 0..300 {
                let mut row = ComponentListRow::new();
                row.add_element(probe(30.0, heights[i % heights.len()]), false, true);
                row.group = i % 7 == 3;
                l.add_row(&row, false);
            }
        }

        // ES's separator pass (before MiSTerStation's single pass)
        let reference = |l: &mut ComponentList| {
            let mut trans = Transform::IDENTITY * l.get_transform();
            let size = l.base.size();
            let dim = trans * Vec3::new(size.x, size.y, 0.0) - trans.translation();
            renderer::push_clip_rect(
                Vec2i::new(trans.translation().x as i32, trans.translation().y as i32),
                Vec2i::new(math::round(dim.x) as i32, math::round(dim.y + 1.0) as i32),
            );
            let camera = math::round(l.camera_offset);
            trans.translate(Vec3::new(0.0, -camera, 0.0));
            let scale_y = trans.m[5].abs().max(0.01);
            let margin = 1.0 / scale_y + 1.0;
            let is_visible = |top: f32, height: f32| -> bool {
                top + height - camera >= -margin && top - camera <= size.y + margin
            };
            renderer::set_matrix(&trans);
            let mut prev_is_group = false;
            let mut y = 0.0;
            for e in &l.list.entries {
                if is_visible(y, 1.0) || is_visible(y - 2.0, 1.0) {
                    if prev_is_group && l.group_separator_color != SEPARATOR_COLOR {
                        let c = l.group_separator_color;
                        renderer::draw_rect(0.0, y - 2.0, size.x, 1.0, c, c);
                    } else {
                        renderer::draw_rect(0.0, y, size.x, 1.0, SEPARATOR_COLOR, SEPARATOR_COLOR);
                    }
                }
                y += row_height(&e.data);
                prev_is_group = e.data.group;
            }
            renderer::draw_rect(0.0, y, size.x, 1.0, SEPARATOR_COLOR, SEPARATOR_COLOR);
            renderer::pop_clip_rect();
        };

        let total = list.borrow().get_total_row_height();
        let mut camera = -20.0;
        let mut checked = 0;
        while camera < total + 20.0 {
            list.borrow_mut().camera_offset = camera;
            list.borrow_mut().render(&Transform::IDENTITY);
            let rendered = rec.frame();
            reference(&mut list.borrow_mut());
            let expected = rec.frame();
            assert!(rendered == expected, "camera {camera}");
            checked += usize::from(!expected.is_empty());
            camera += 13.7;
        }
        assert!(checked > 500);
    }

    #[test]
    fn parent_size_change_is_deferred_to_the_list() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (list, probes) = list_with_rows(200.0, 100.0, &[40.0; 2]);
        let id = probes[0].borrow().id();
        probes[0].borrow_mut().set_size(30.0, 60.0);
        notify_parent_size_changed(id);
        // not yet
        assert_eq!(probes[1].borrow().get_position().y, 40.0);
        window::flush_deferred();
        assert_eq!(probes[1].borrow().get_position().y, 60.0);
        drop(list);
        // the list is gone: nothing happens
        notify_parent_size_changed(id);
        window::flush_deferred();
        assert!(ROW_PARENTS.with(|p| !p.borrow().contains_key(&id)));
    }

    /// A menu theme showing group headers, for the length of a test (the
    /// menu theme is per thread).
    fn groups_visible() {
        use crate::core::components::menu_theme::{MenuGroup, MenuTheme, set_menu_theme};
        set_menu_theme(Some(MenuTheme {
            group: MenuGroup {
                visible: true,
                ..MenuTheme::default().group
            },
            ..MenuTheme::default()
        }));
    }

    fn probe_row(h: f32) -> (ComponentListRow, Rc<RefCell<Probe>>) {
        let p = probe(30.0, h);
        let mut row = ComponentListRow::new();
        row.add_element(gui_component::make(BasicComponent::default()), true, true);
        row.add_element(p.clone(), false, true);
        (row, p)
    }

    #[test]
    fn group_headers_are_hidden_unless_themed() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::menu_theme::set_menu_theme(None);
        let list = ComponentList::new();
        list.borrow_mut().set_size(400.0, 300.0);
        list.borrow_mut().add_group("HIDDEN", false);
        assert_eq!(list.borrow().size(), 0);
        list.borrow_mut().add_group("FORCED", true);
        assert_eq!(list.borrow().size(), 1);
        let row = list.borrow().ilist().entries[0].data.clone();
        assert!(row.group && !row.selectable);
        let header = row.elements[0].component.borrow();
        let header = header
            .as_any()
            .downcast_ref::<GroupHeaderComponent>()
            .unwrap();
        assert_eq!(header.text(), "FORCED");
        // unpadded: the whole width, from x = 0
        assert_eq!(header.get_position().x, 0.0);
        assert_eq!(header.get_size().x, 400.0);
    }

    #[test]
    fn the_cursor_skips_group_headers() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        groups_visible();
        let cfg = keyboard();
        let list = ComponentList::new();
        list.borrow_mut().set_size(400.0, 1000.0);
        list.borrow_mut().add_group("FIRST", false);
        let (r1, _) = probe_row(40.0);
        list.borrow_mut().add_row(&r1, false);
        // the cursor starts on the first selectable row
        assert_eq!(list.borrow().get_cursor_id(), 1);
        list.borrow_mut().add_group("SECOND", false);
        let (r3, _) = probe_row(40.0);
        list.borrow_mut().add_row(&r3, false);

        // down jumps over the header, up too, and up at the top stays
        let mut l = list.borrow_mut();
        assert!(l.input(&cfg, key(SDLK_DOWN, 1)));
        l.input(&cfg, key(SDLK_DOWN, 0));
        assert_eq!(l.get_cursor_id(), 3);
        assert!(l.input(&cfg, key(SDLK_UP, 1)));
        l.input(&cfg, key(SDLK_UP, 0));
        assert_eq!(l.get_cursor_id(), 1);
        assert!(!l.input(&cfg, key(SDLK_UP, 1)));
        l.input(&cfg, key(SDLK_UP, 0));
        assert_eq!(l.get_cursor_id(), 1);

        // setCursorIndex on a header: the next selectable row
        l.set_cursor_to_row(2, false);
        assert_eq!(l.get_cursor_id(), 3);

        // a trailing header is dropped, with its component
        l.add_group("EMPTY", false);
        let children = l.base().get_child_count();
        l.remove_last_row_if_group();
        assert_eq!(l.size(), 4);
        assert_eq!(l.base().get_child_count(), children - 1);
        l.remove_last_row_if_group();
        assert_eq!(l.size(), 4);
        drop(l);
        crate::core::components::menu_theme::set_menu_theme(None);
    }

    #[test]
    fn user_data_removal_and_clearing() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let list = ComponentList::new();
        list.borrow_mut().set_size(400.0, 300.0);
        let mut probes = Vec::new();
        for name in ["a", "b", "c"] {
            let (row, p) = probe_row(40.0);
            list.borrow_mut().add_row_ex(&row, name == "b", true, name);
            probes.push(p);
        }
        let mut l = list.borrow_mut();
        assert_eq!(l.get_selected_user_data(), "b");
        assert_eq!(l.base().get_child_count(), 6);

        assert!(l.remove_row("a"));
        assert!(!l.remove_row("a"));
        assert_eq!(l.size(), 2);
        assert_eq!(l.base().get_child_count(), 4);
        // the cursor follows its row, and the rows below move up
        assert_eq!(l.get_selected_user_data(), "b");
        assert_eq!(probes[1].borrow().get_position().y, 0.0);

        l.clear_rows();
        assert_eq!(l.size(), 0);
        assert_eq!(l.base().get_child_count(), 0);
        assert_eq!(l.get_selected_user_data(), "");
    }

    #[test]
    fn rows_added_without_layout_are_laid_out_by_the_next_size() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let list = ComponentList::new();
        let (r0, p0) = probe_row(40.0);
        let (r1, p1) = probe_row(30.0);
        list.borrow_mut().add_row_ex(&r0, false, false, "");
        list.borrow_mut().add_row_ex(&r1, false, false, "");
        assert_eq!(p1.borrow().get_position(), Vec3::ZERO);
        list.borrow_mut().set_size(300.0, 200.0);
        assert_eq!(p0.borrow().get_position(), Vec3::new(260.0, 0.0, 0.0));
        assert_eq!(p1.borrow().get_position(), Vec3::new(260.0, 40.0, 0.0));
    }

    #[test]
    fn rows_outside_the_visible_area_are_not_drawn() {
        let _lock = crate::core::test_lock::lock();
        let _rec = Recorder::install(1280, 720);
        test_util::screen();
        let list = ComponentList::new();
        list.borrow_mut().set_size(200.0, 100.0);
        let renders = Rc::new(Cell::new(0));
        for _ in 0..50 {
            let p = probe(30.0, 40.0);
            p.borrow_mut().renders = renders.clone();
            let mut row = ComponentListRow::new();
            row.add_element(p, false, true);
            list.borrow_mut().add_row(&row, false);
        }
        // rows at 0, 40 and 80 are (partly) visible, the one at 120 is not
        list.borrow_mut().render(&Transform::IDENTITY);
        assert_eq!(renders.get(), 3);

        // in the middle
        renders.set(0);
        list.borrow_mut().move_cursor(25);
        let cam = list.borrow().camera_offset();
        list.borrow_mut().render(&Transform::IDENTITY);
        let expected = (0..50)
            .filter(|i| {
                let top = *i as f32 * 40.0;
                top + 40.0 - cam >= -2.0 && top - cam <= 102.0
            })
            .count();
        assert_eq!(renders.get() as usize, expected);
    }

    #[test]
    fn focus_all_elements_rows_notify_every_element() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let list = ComponentList::new();
        list.borrow_mut().set_size(200.0, 100.0);
        let first = probe(10.0, 20.0);
        let last = probe(10.0, 20.0);
        let mut row = ComponentListRow::new();
        row.add_element(first.clone(), true, true);
        row.add_element(last.clone(), false, true);
        row.focus_all_elements = true;
        list.borrow_mut().add_row(&row, true);
        assert!(first.borrow().focused && last.borrow().focused);

        // ES's rows: the rightmost element only
        let es_first = probe(10.0, 20.0);
        let mut row = ComponentListRow::new();
        row.add_element(es_first.clone(), true, true);
        row.add_element(probe(10.0, 20.0), false, true);
        list.borrow_mut().add_row(&row, true);
        assert!(!first.borrow().focused && !last.borrow().focused);
        assert!(!es_first.borrow().focused);
    }

    #[test]
    fn update_types_and_read_only() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let cfg = keyboard();
        let (list, probes) = list_with_rows(200.0, 100.0, &[40.0; 3]);
        let mut l = list.borrow_mut();
        assert_eq!(l.update_type(), UpdateType::WhenSelected);
        l.set_update_type(UpdateType::Always);
        l.update(16);
        assert!(probes.iter().all(|p| p.borrow().updates == 1));
        l.set_update_type(UpdateType::Never);
        l.update(16);
        assert!(probes.iter().all(|p| p.borrow().updates == 1));

        l.set_read_only(true);
        assert!(!l.input(&cfg, key(SDLK_DOWN, 1)));
        assert_eq!(probes[0].borrow().inputs, 0);
    }

    #[test]
    fn a_themed_scrollbar_follows_the_camera() {
        use crate::core::components::menu_theme::{MenuTheme, set_menu_theme};
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        test_util::screen();
        let mut theme = MenuTheme::default();
        theme.scrollbar.color = 0xFF0000FF;
        set_menu_theme(Some(theme));
        let (list, _) = list_with_rows(200.0, 100.0, &[40.0; 10]);
        set_menu_theme(None);
        assert!(list.borrow().scrollbar().is_some());
        list.borrow_mut().move_cursor(9);
        list.borrow_mut().render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let bar = cmds.last().unwrap();
        assert_eq!(bar.verts[0].col, 0xFF0000FF);
        // at the bottom of the list's right edge (Batocera's integer
        // thumb leaves the last pixel)
        assert_eq!(bar.verts[3].pos.x, 200.0);
        assert_eq!(bar.verts[3].pos.y, 99.0);

        // no theme color: no scrollbar at all
        let (plain, _) = list_with_rows(200.0, 100.0, &[40.0; 10]);
        assert!(plain.borrow().scrollbar().is_none());
    }
}
