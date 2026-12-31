//! Batocera's system view shown by another control than the carousel
//! (`SystemViewControlWrapper`): a text list (`<textlist name="textlist">`
//! in the `system` view of a `batocera` theme) or an image grid
//! (`<imagegrid name="imagegrid">`, its tiles the view's `gridtile`
//! elements, its groups upstream 03b7455a's), whichever comes first in
//! this order. Both are the game lists' components, filled with systems.
//!
//! A view with the carousel has no [`SystemControl`]: its cost is one test
//! per call. With one, the control keeps the cursor, in the order it shows
//! the systems in, and draws them; the view's own list keeps the systems
//! and their extras in the order of the systems, its cursor and scroll
//! state following the control's ([`SystemView::sync_control`]), so that
//! the extras, their transitions and the info bar work as with the
//! carousel. The control tells its moves through a flag the view reads
//! after each call into it: the mouse calls it without the view.

use super::{
    Cell, ComponentRef, CursorState, GuiComponent, IListComponent, Input, InputConfig, Rc, RefCell,
    SystemDataRef, SystemView, ThemeData, Vec2, gui_component, theme_ext, theme_flags,
};
use crate::app::components::text_list_component::TextListComponent;
use crate::app::views::gamelist::game_binding::{SystemBindingSource, TemplateBindingSource};
use crate::core::components::image_grid_component::{ImageGridComponent, ImageGridObject};
use crate::core::components::list_grouping::ListGrouping;
use crate::core::settings;
use crate::core::theme_data::Binding;

/// The transition of the extras, and its duration, without a carousel to
/// tell them (`getViewElements`).
pub(super) const TRANSITION: &str = "fade";
pub(super) const TRANSITION_SPEED: f32 = 350.0;

/// A system in the grid.
impl ImageGridObject for SystemDataRef {
    fn is_folder(&self) -> bool {
        false
    }

    fn property(&self, name: &str) -> String {
        self.get_property(name)
            .map_or(String::new(), |v| v.as_text())
    }

    fn bound(&self, binding: &Binding) -> String {
        binding.resolve_string(&SystemBindingSource::new(self.clone()), false)
    }
}

enum Kind {
    Grid(Rc<RefCell<ImageGridComponent<SystemDataRef>>>),
    TextList(Rc<RefCell<TextListComponent<SystemDataRef>>>),
}

/// Runs `$body` with `$c` the component of `$kind`, borrowed.
macro_rules! with_component {
    ($kind:expr, $c:ident => $body:expr) => {
        match $kind {
            Kind::Grid(c) => {
                #[allow(unused_mut)]
                let mut $c = c.borrow_mut();
                $body
            }
            Kind::TextList(c) => {
                #[allow(unused_mut)]
                let mut $c = c.borrow_mut();
                $body
            }
        }
    };
}

/// The control showing the systems in place of the carousel.
pub(super) struct SystemControl {
    kind: Kind,
    /// The cursor's last change, to be told to the view.
    changed: Rc<Cell<Option<CursorState>>>,
    /// `hasGroups()`: the grid's `groupBy` is set.
    grouped: bool,
}

impl SystemControl {
    /// The control `theme` asks for, for a view of `size`; `None`: the
    /// carousel.
    pub(super) fn from_theme(theme: &Rc<ThemeData>, size: Vec2) -> Option<Self> {
        if !theme.is_batocera() {
            return None;
        }
        let changed: Rc<Cell<Option<CursorState>>> = Rc::default();
        let flag = changed.clone();
        let on_change = Some(Rc::new(move |state| flag.set(Some(state))) as Rc<_>);

        if theme
            .get_element("system", "textlist", "textlist")
            .is_some()
        {
            let mut list = TextListComponent::<SystemDataRef>::new();
            list.set_cursor_changed_callback(on_change);
            list.set_item_template_binder(Some(Rc::new(bind_template)));
            list.set_entry_reader(Some(ImageGridObject::value));
            place(&mut list, theme, "textlist", size);
            return Some(Self {
                kind: Kind::TextList(gui_component::make(list)),
                changed,
                grouped: false,
            });
        }

        let elem = theme.get_element("system", "imagegrid", "imagegrid")?;
        let mut grid = ImageGridComponent::<SystemDataRef>::new();
        grid.set_cursor_changed_callback(on_change);
        grid.set_item_template_binder(Some(Rc::new(
            |system: &SystemDataRef, instance: &ComponentRef| {
                bind_template(system, system.get_name(), instance);
            },
        )));
        // (without `AsyncImages`: the tiles in view load first)
        grid.set_deferred_tiles();
        place(&mut grid, theme, "imagegrid", size);
        Some(Self {
            kind: Kind::Grid(gui_component::make(grid)),
            changed,
            grouped: ListGrouping::group_by(elem).is_some(),
        })
    }

    /// `ControlWrapper::add`. The grid shows the `image` property (the
    /// theme's logo), or the user's picture of the system, as the carousel.
    pub(super) fn add(&self, system: &SystemDataRef) {
        let name = system.get_name();
        match &self.kind {
            Kind::Grid(grid) => {
                let image = crate::app::user_logos::find(name).unwrap_or_else(|| {
                    let image = ImageGridObject::property(system, "image");
                    match crate::app::user_logos::shipped(name) {
                        Some(shipped) if image.is_empty() || system.borrows_theme() => {
                            shipped.to_owned()
                        }
                        _ => image,
                    }
                });
                grid.borrow_mut().add(name, &image, system.clone());
            }
            Kind::TextList(list) => {
                let label = crate::app::user_logos::label(system);
                list.borrow_mut().add(label, system.clone(), 0);
            }
        }
    }

    pub(super) fn component(&self) -> ComponentRef {
        match &self.kind {
            Kind::Grid(grid) => grid.clone(),
            Kind::TextList(list) => list.clone(),
        }
    }

    /// Runs `f` on the control.
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut dyn GuiComponent) -> R) -> R {
        with_component!(&self.kind, c => f(&mut *c))
    }

    pub(super) fn grouped(&self) -> bool {
        self.grouped
    }

    /// `setCursor`.
    fn select(&self, system: &SystemDataRef) {
        with_component!(&self.kind, c => {
            let entries = &c.ilist().entries;
            if let Some(i) = entries.iter().position(|e| Rc::ptr_eq(&e.object, system)) {
                c.set_cursor_index(i);
            }
        });
    }

    /// `moveSelectionBy`, without its repetition: `count` systems further
    /// in the order shown, wrapping around.
    fn move_by(&self, count: i32) {
        with_component!(&self.kind, c => {
            c.stop_scrolling(false);
            let n = c.size();
            if n > 0 {
                let cursor = (c.ilist().cursor + count).rem_euclid(n);
                c.set_cursor_index(usize::try_from(cursor).unwrap_or(0));
            }
        });
    }

    fn stop(&self) {
        with_component!(&self.kind, c => c.stop_scrolling(false));
    }

    /// Ends the moves of the control at once (`finishAnimation`).
    pub(super) fn finish_moves(&self) {
        if let Kind::Grid(grid) = &self.kind {
            grid.borrow_mut().finish_moves();
        }
    }

    /// See `ImageGridComponent::hurry_reloads`.
    pub(super) fn hurry_reloads(&self) {
        if let Kind::Grid(grid) = &self.kind {
            grid.borrow().hurry_reloads();
        }
    }
}

/// `getDefaultElements`, then the theme.
fn place<C: GuiComponent>(control: &mut C, theme: &Rc<ThemeData>, element: &str, size: Vec2) {
    control.set_default_z_index(40.0);
    control.set_z_index(40.0);
    let height = 0.2325 * size.y;
    control.set_size(size.x, height);
    control.set_position(0.0, 0.5 * (size.y - height), 0.0);
    control.apply_theme(theme, "system", element, theme_flags::ALL);
}

/// An `<itemTemplate>` instance shows `system`.
fn bind_template(system: &SystemDataRef, label: &str, instance: &ComponentRef) {
    let size = instance.borrow().get_size();
    theme_ext::update_bindings(
        instance,
        &TemplateBindingSource::of_system(system.clone(), label, size),
    );
}

impl SystemView {
    /// The view follows the control's cursor (nothing with the carousel):
    /// to be called after what may move it.
    pub(super) fn sync_control(&mut self) {
        let Some(control) = &self.control else {
            return;
        };
        let state = control.changed.take();
        with_component!(&control.kind, c => {
            let list = c.ilist();
            self.list.scroll_velocity = list.scroll_velocity.signum();
            self.list.scroll_tier = list.scroll_tier;
        });
        let cursor = match &control.kind {
            Kind::Grid(grid) => grid.borrow().source_cursor(),
            Kind::TextList(list) => list.borrow().source_cursor(),
        };
        if let Some(state) = state
            && (0..self.list.size()).contains(&cursor)
        {
            self.list.cursor = cursor;
            self.on_cursor_changed(state);
        }
    }

    /// `f` on the control if there is one, then the view follows it.
    /// Returns whether there is one.
    fn on_control(&mut self, f: impl FnOnce(&SystemControl)) -> bool {
        let Some(control) = &self.control else {
            return false;
        };
        f(control);
        self.sync_control();
        true
    }

    /// `stopScrolling`, of the carousel or of the control.
    pub(super) fn halt(&mut self) {
        if !self.on_control(SystemControl::stop) {
            self.stop_scrolling(false);
        }
    }

    /// `setCursor`: the system at `index`.
    pub(super) fn move_to(&mut self, index: usize) {
        let system = self.list.entries[index].object.clone();
        if !self.on_control(|c| c.select(&system)) {
            self.set_cursor_index(index);
        }
    }

    /// `moveSelectionBy` of the control; false with the carousel.
    pub(super) fn move_control_by(&mut self, count: i32) -> bool {
        self.on_control(|c| c.move_by(count))
    }

    /// The directions, L1 / R1 and L2 / R2 on the control (a press or a
    /// release). Returns whether the control took it.
    ///
    /// The grid takes the directions, and L1 / R1 as pages. The text list
    /// is a vertical carousel: up / down and L2 / R2 by one system,
    /// right / left (with `QuickSystemSelect`) and R1 / L1 to the next or
    /// previous group.
    pub(super) fn control_input(&mut self, config: &InputConfig, input: Input) -> bool {
        let Some(control) = &self.control else {
            return false;
        };
        let is = |name: &str| config.is_mapped_like(name, input);
        let pressed = input.value != 0;
        let taken = match &control.kind {
            Kind::Grid(grid) => {
                let page = is("rightshoulder") || is("leftshoulder");
                let mut grid = grid.borrow_mut();
                if page && pressed {
                    grid.page_input(is("rightshoulder"));
                    true
                } else if page {
                    grid.release_input();
                    false
                } else {
                    grid.input(config, input)
                }
            }
            Kind::TextList(list) => {
                let quick = pressed && settings::get_bool("QuickSystemSelect");
                let forward = is("rightshoulder") || (quick && is("right"));
                let backward = is("leftshoulder") || (quick && is("left"));
                if pressed && (forward || backward) {
                    // (the systems' order: a theme may group the rows)
                    let target = self.move_cursor_fast(forward);
                    if target != self.list.cursor {
                        self.halt();
                        self.move_to(usize::try_from(target).unwrap_or(0));
                    }
                    return true;
                }
                let mut list = list.borrow_mut();
                let step = is("righttrigger") || is("lefttrigger");
                if step && pressed {
                    list.list_input(if is("righttrigger") { 1 } else { -1 });
                    true
                } else if step {
                    list.stop_scrolling(false);
                    false
                } else if forward || backward {
                    // (the release of a fast move, not a page of the list)
                    false
                } else {
                    list.input(config, input)
                }
            }
        };
        self.sync_control();
        taken
    }
}

#[cfg(test)]
mod tests;
