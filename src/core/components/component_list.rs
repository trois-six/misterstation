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

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::i_list::{
    CursorState, Entry, IList, IListComponent, LIST_SCROLL_STYLE_SLOW, ListLoopType,
};
use crate::core::gui_component::{ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec2i, Vec3};
use crate::core::renderer::{self, Blend};
use crate::core::window;

const TOTAL_HORIZONTAL_PADDING_PX: i32 = 20;

/// `ComponentListRow::input_handler`: called with the input while the row
/// is highlighted; returns true if the input has been consumed. Shared
/// because ES copies rows (`addRow` takes a copy, and GUIs reuse a row
/// object, handler included, for the next row).
pub type InputHandler = Rc<dyn Fn(&InputConfig, Input) -> bool>;

/// `std::function<void(CursorState state)>` of `setCursorChangedCallback`.
pub type CursorChangedCallback = Rc<dyn Fn(CursorState)>;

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
#[derive(Clone, Default)]
pub struct ComponentListRow {
    pub elements: Vec<ComponentListElement>,

    /// The input handler is called when the user enters any input while
    /// this row is highlighted (including up/down). Return false to let the
    /// list try to use it or true if the input has been consumed. If no
    /// input handler is supplied (`None`), the default behavior is to
    /// forward the input to the rightmost element in the currently selected
    /// row.
    pub input_handler: Option<InputHandler>,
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
        self.elements.push(ComponentListElement::new(
            component,
            resize_width,
            invert_when_selected,
        ));
    }

    /// `makeAcceptInputHandler`: utility method for making an input handler
    /// for "when the users presses A on this, do func."
    pub fn make_accept_input_handler(&mut self, func: impl Fn() + 'static) {
        self.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
            if config.is_mapped_to("a", input) && input.value != 0 {
                func();
                return true;
            }
            false
        }));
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

/// `class ComponentList : public IList<ComponentListRow, void*>`.
pub struct ComponentList {
    base: GuiComponentBase,
    list: IList<ComponentListRow, ()>,

    focused: bool,

    selector_bar_offset: f32,
    camera_offset: f32,

    cursor_changed_callback: Option<CursorChangedCallback>,

    self_weak: Weak<RefCell<ComponentList>>,
}

impl ComponentList {
    /// `ComponentList(window)`, shared (see the module docs).
    pub fn new() -> Rc<RefCell<Self>> {
        Rc::new_cyclic(|self_weak| {
            RefCell::new(Self {
                base: GuiComponentBase::new(),
                list: IList::new(&LIST_SCROLL_STYLE_SLOW, ListLoopType::NeverLoop),
                focused: false,
                selector_bar_offset: 0.0,
                camera_offset: 0.0,
                cursor_changed_callback: None,
                self_weak: self_weak.clone(),
            })
        })
    }

    /// `addRow(row, setCursorHere = false)`.
    pub fn add_row(&mut self, row: &ComponentListRow, set_cursor_here: bool) {
        let e = Entry {
            name: String::new(),
            object: (),
            data: row.clone(),
        };

        self.add(e);

        for el in &row.elements {
            let id = el.component.borrow().id();
            ROW_PARENTS.with(|p| p.borrow_mut().insert(id, self.self_weak.clone()));
            self.base.add_child(el.component.clone());
        }

        let last = self.list.entries.len() - 1;
        self.update_element_size(last);
        self.update_element_position(last);

        if set_cursor_here {
            self.list.cursor = last as i32;
            self.on_cursor_changed(CursorState::Stopped);
        }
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
    pub fn get_cursor_changed_callback(&self) -> Option<&CursorChangedCallback> {
        self.cursor_changed_callback.as_ref()
    }

    /// `updateCameraOffset`.
    fn update_camera_offset(&mut self) {
        // move the camera to scroll
        let size = self.base.size();
        let total_height = self.get_total_row_height();
        if total_height > size.y {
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
    fn update_element_position(&self, row: usize) {
        let mut y_offset = 0.0;
        for e in &self.list.entries[..row] {
            y_offset += row_height(&e.data);
        }

        // assumes updateElementSize has already been called
        let row = &self.list.entries[row].data;
        let row_height = row_height(row);

        let mut x = (TOTAL_HORIZONTAL_PADDING_PX / 2) as f32;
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
        let mut width = self.base.size().x - TOTAL_HORIZONTAL_PADDING_PX as f32;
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
    pub fn selector_bar_offset(&self) -> f32 {
        self.selector_bar_offset
    }

    /// `mCameraOffset`.
    pub fn camera_offset(&self) -> f32 {
        self.camera_offset
    }

    /// `mFocused`.
    pub fn is_focused(&self) -> bool {
        self.focused
    }
}

/// `getRowHeight(const ComponentListRow&)`: returns the highest component
/// height found in the row.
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
    type UserData = ();

    fn ilist(&self) -> &IList<ComponentListRow, ()> {
        &self.list
    }
    fn ilist_mut(&mut self) -> &mut IList<ComponentListRow, ()> {
        &mut self.list
    }

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self, state: CursorState) {
        // update the selector bar position
        // in the future this might be animated
        self.selector_bar_offset = 0.0;
        for i in 0..self.list.cursor as usize {
            self.selector_bar_offset += row_height(&self.list.entries[i].data);
        }

        self.update_camera_offset();

        // this is terribly inefficient but we don't know what we came from so...
        if self.size() != 0 {
            for e in &self.list.entries {
                if let Some(last) = e.data.elements.last() {
                    last.component.borrow_mut().on_focus_lost();
                }
            }

            if let Some(last) = self.list.entries[self.list.cursor as usize]
                .data
                .elements
                .last()
            {
                last.component.borrow_mut().on_focus_gained();
            }
        }

        if let Some(cb) = self.cursor_changed_callback.clone() {
            cb(state);
        }

        self.update_help_prompts();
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
        for i in 0..self.list.entries.len() {
            self.update_element_size(i);
            self.update_element_position(i);
        }

        self.update_camera_offset();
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

        // give it to the current row's input handler
        let row = &self.list.entries[self.list.cursor as usize].data;
        if let Some(handler) = row.input_handler.clone() {
            if handler(config, input) {
                return true;
            }
        } else {
            // no input handler assigned, do the default, which is to give it to the rightmost element in the row
            if let Some(last) = row.elements.last() {
                if last.component.borrow_mut().input(config, input) {
                    return true;
                }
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
        self.list_update(delta_time);

        if self.size() != 0 {
            // update our currently selected row
            for el in &self.list.entries[self.list.cursor as usize].data.elements {
                el.component.borrow_mut().update(delta_time);
            }
        }
    }

    /// ES quirk: ignores `isVisible()` (like ES's override).
    fn render(&mut self, parent_trans: &Transform) {
        if self.size() == 0 {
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
        trans.translate(Vec3::new(0.0, -math::round(self.camera_offset), 0.0));

        // draw our entries
        // (ES collects the skipped elements in `drawAfterCursor`; they are
        // the cursor row's elements without invert_when_selected, rendered
        // again below in the same order.)
        let cursor = self.list.cursor as usize;
        let mut draw_after_cursor = false;
        for (i, entry) in self.list.entries.iter().enumerate() {
            let draw_all = !self.focused || i != cursor;
            for el in &entry.data.elements {
                if draw_all || el.invert_when_selected {
                    el.component.borrow_mut().render(&trans);
                } else {
                    draw_after_cursor = true;
                }
            }
        }

        // custom rendering
        renderer::set_matrix(&trans);

        // draw selector bar
        if self.focused {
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
        let mut y = 0.0;
        for e in &self.list.entries {
            renderer::draw_rect(0.0, y, size.x, 1.0, 0xC6C7C6FF, 0xC6C7C6FF);
            y += row_height(&e.data);
        }
        renderer::draw_rect(0.0, y, size.x, 1.0, 0xC6C7C6FF, 0xC6C7C6FF);

        renderer::pop_clip_rect();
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
}
