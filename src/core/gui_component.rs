//! Port of `es-core/src/GuiComponent.{h,cpp}`.
//!
//! Ownership model (see `docs/ARCHITECTURE.md`):
//! * a component that ES keeps as a plain member and `addChild(&mMember)`s
//!   is an `Rc<RefCell<T>>` field, and a clone of it (as [`ComponentRef`]) is
//!   pushed in `base.children`, so the default `input`/`update`/`render`
//!   traverse it exactly like ES traverses `mChildren`;
//! * `std::shared_ptr<GuiComponent>` in ES is [`ComponentRef`] too;
//! * there is no parent pointer. The two things ES reads through `mParent`
//!   are provided differently: the parent's size (for `applyTheme`) is a
//!   shared cell, and `updateHelpPrompts()` asks the window to refresh the
//!   prompts of the top GUI, which is what ES ends up doing.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use super::animations::{Animation, AnimationController, FinishedCallback};
use super::help_prompt::HelpPrompt;
use super::help_style::HelpStyle;
use super::input_config::{Input, InputConfig};
use super::math::{Transform, Vec2, Vec3, deg_to_rad};
use super::renderer;
use super::theme_data::{ThemeData, theme_flags};
use super::window;

/// A component shared between owners: `std::shared_ptr<GuiComponent>`, or a
/// member registered with `addChild`.
pub type ComponentRef = Rc<RefCell<dyn GuiComponent>>;

/// Unique identity of a component, used where ES compares `this` pointers
/// (`Window::removeGui(this)`, `peekGui() == this`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ComponentId(u64);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl ComponentId {
    fn next() -> Self {
        Self(NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// Wraps a component for sharing (`std::make_shared`).
pub fn make<T: GuiComponent>(component: T) -> Rc<RefCell<T>> {
    Rc::new(RefCell::new(component))
}

/// Upcasts a typed shared component to a [`ComponentRef`].
pub fn as_ref<T: GuiComponent>(c: &Rc<RefCell<T>>) -> ComponentRef {
    c.clone()
}

pub const MAX_ANIMATIONS: usize = 4;

/// The data members of ES's `GuiComponent`.
pub struct GuiComponentBase {
    id: ComponentId,
    pub opacity: u8,
    pub children: Vec<ComponentRef>,
    pub position: Vec3,
    pub origin: Vec2,
    pub rotation_origin: Vec2,
    size: Rc<Cell<Vec2>>,
    parent_size: Option<Weak<Cell<Vec2>>>,
    pub rotation: f32,
    pub scale: f32,
    pub default_z_index: f32,
    pub z_index: f32,
    pub is_processing: bool,
    pub visible: bool,
    transform: Transform,
    animation_map: [Option<AnimationController>; MAX_ANIMATIONS],
}

impl Default for GuiComponentBase {
    fn default() -> Self {
        Self::new()
    }
}

impl GuiComponentBase {
    pub fn new() -> Self {
        Self {
            id: ComponentId::next(),
            opacity: 255,
            children: Vec::new(),
            position: Vec3::ZERO,
            origin: Vec2::ZERO,
            rotation_origin: Vec2::new(0.5, 0.5),
            size: Rc::new(Cell::new(Vec2::ZERO)),
            parent_size: None,
            rotation: 0.0,
            scale: 1.0,
            default_z_index: 0.0,
            z_index: 0.0,
            is_processing: false,
            visible: true,
            transform: Transform::IDENTITY,
            animation_map: Default::default(),
        }
    }

    pub fn id(&self) -> ComponentId {
        self.id
    }

    /// `mSize`.
    pub fn size(&self) -> Vec2 {
        self.size.get()
    }

    /// Assigns `mSize` directly, without `onSizeChanged()` (ES code that
    /// writes `mSize = ...`).
    pub fn set_size_raw(&mut self, size: Vec2) {
        self.size.set(size);
    }

    /// `getParent() ? getParent()->getSize() : screen size`.
    pub fn parent_size(&self) -> Option<Vec2> {
        self.parent_size
            .as_ref()
            .and_then(Weak::upgrade)
            .map(|c| c.get())
    }

    /// `getParent() != NULL`.
    pub fn has_parent(&self) -> bool {
        self.parent_size
            .as_ref()
            .is_some_and(|w| w.strong_count() > 0)
    }

    /// The parent size, or the screen size when there is no parent: the
    /// `scale` used by every `applyTheme`.
    pub fn parent_size_or_screen(&self) -> Vec2 {
        self.parent_size().unwrap_or_else(|| {
            Vec2::new(
                renderer::get_screen_width() as f32,
                renderer::get_screen_height() as f32,
            )
        })
    }

    // Children -----------------------------------------------------------

    /// `addChild`.
    pub fn add_child(&mut self, cmp: ComponentRef) {
        cmp.borrow_mut().base_mut().parent_size = Some(Rc::downgrade(&self.size));
        self.children.push(cmp);
    }

    /// `removeChild`.
    pub fn remove_child(&mut self, cmp: &ComponentRef) {
        if let Some(i) = self.children.iter().position(|c| Rc::ptr_eq(c, cmp)) {
            let c = self.children.remove(i);
            if let Ok(mut c) = c.try_borrow_mut() {
                c.base_mut().parent_size = None;
            }
        }
    }

    /// `clearChildren`.
    pub fn clear_children(&mut self) {
        self.children.clear();
    }

    /// `sortChildren`: stable sort by z-index.
    pub fn sort_children(&mut self) {
        self.children.sort_by(|a, b| {
            a.borrow()
                .base()
                .z_index
                .total_cmp(&b.borrow().base().z_index)
        });
    }

    pub fn get_child_count(&self) -> usize {
        self.children.len()
    }

    pub fn get_child(&self, i: usize) -> &ComponentRef {
        &self.children[i]
    }

    // Animations ----------------------------------------------------------

    pub fn set_animation(
        &mut self,
        animation: Box<dyn Animation>,
        delay: i32,
        finished_callback: Option<FinishedCallback>,
        reverse: bool,
        slot: usize,
    ) {
        assert!(slot < MAX_ANIMATIONS);
        // The old controller (and its finished callback) is dropped after
        // the new one is installed, like ES.
        let old = self.animation_map[slot].replace(AnimationController::new(
            animation,
            delay,
            finished_callback,
            reverse,
        ));
        drop(old);
    }

    pub fn stop_animation(&mut self, slot: usize) -> bool {
        self.animation_map[slot].take().is_some()
    }

    pub fn cancel_animation(&mut self, slot: usize) -> bool {
        match self.animation_map[slot].take() {
            Some(mut a) => {
                a.remove_finished_callback();
                true
            }
            None => false,
        }
    }

    pub fn finish_animation(&mut self, slot: usize) -> bool {
        match self.animation_map[slot].take() {
            Some(mut a) => {
                let remaining = a.get_animation().get_duration() - a.get_time();
                let done = a.update(remaining);
                debug_assert!(done);
                true
            }
            None => false,
        }
    }

    pub fn advance_animation(&mut self, slot: usize, time: i32) -> bool {
        let Some(anim) = self.animation_map[slot].as_mut() else {
            return false;
        };
        if anim.update(time) {
            self.animation_map[slot] = None;
        }
        true
    }

    pub fn stop_all_animations(&mut self) {
        for i in 0..MAX_ANIMATIONS {
            self.stop_animation(i);
        }
    }

    pub fn cancel_all_animations(&mut self) {
        for i in 0..MAX_ANIMATIONS {
            self.cancel_animation(i);
        }
    }

    pub fn is_animation_playing(&self, slot: usize) -> bool {
        self.animation_map[slot].is_some()
    }

    pub fn is_animation_reversed(&self, slot: usize) -> bool {
        self.animation_map[slot]
            .as_ref()
            .expect("no animation in slot")
            .is_reversed()
    }

    pub fn get_animation_time(&self, slot: usize) -> i32 {
        self.animation_map[slot]
            .as_ref()
            .expect("no animation in slot")
            .get_time()
    }

    /// `updateSelf`: advances animations.
    pub fn update_self(&mut self, delta_time: i32) {
        for i in 0..MAX_ANIMATIONS {
            self.advance_animation(i, delta_time);
        }
    }

    /// `updateChildren`.
    pub fn update_children(&self, delta_time: i32) {
        for c in &self.children {
            c.borrow_mut().update(delta_time);
        }
    }

    /// `renderChildren`.
    pub fn render_children(&self, transform: &Transform) {
        for c in &self.children {
            c.borrow_mut().render(transform);
        }
    }

    /// `getCenter`.
    pub fn get_center(&self) -> Vec2 {
        let size = self.size();
        Vec2::new(
            self.position.x - size.x * self.origin.x + size.x / 2.0,
            self.position.y - size.y * self.origin.y + size.y / 2.0,
        )
    }

    fn compute_transform(&mut self, rotation_size: Vec2) -> Transform {
        let mut t = Transform::IDENTITY;
        t.translate(self.position);
        if self.scale != 1.0 {
            t.scale(self.scale);
        }
        if self.rotation != 0.0 {
            // offset between origin and rotation origin
            let x_off = (self.origin.x - self.rotation_origin.x) * rotation_size.x;
            let y_off = (self.origin.y - self.rotation_origin.y) * rotation_size.y;
            if x_off != 0.0 || y_off != 0.0 {
                t.translate(Vec3::new(-x_off, -y_off, 0.0));
            }
            t.rotate_z(self.rotation);
            if x_off != 0.0 || y_off != 0.0 {
                t.translate(Vec3::new(x_off, y_off, 0.0));
            }
        }
        let size = self.size();
        t.translate(Vec3::new(
            -self.origin.x * size.x,
            -self.origin.y * size.y,
            0.0,
        ));
        self.transform = t;
        t
    }
}

impl Drop for GuiComponentBase {
    fn drop(&mut self) {
        // ~GuiComponent: cancelAllAnimations() (no finished callbacks).
        self.cancel_all_animations();
    }
}

/// Blanket `Any` access so components can be downcast
/// (`dynamic_cast<T*>(component)` in ES).
pub trait AsAny: Any {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Any> AsAny for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// `class GuiComponent`. Methods ES declares `virtual` may be overridden;
/// the others are provided and should not be.
pub trait GuiComponent: AsAny {
    fn base(&self) -> &GuiComponentBase;
    fn base_mut(&mut self) -> &mut GuiComponentBase;

    // virtual ---------------------------------------------------------------

    fn text_input(&mut self, text: &str) {
        for c in &self.base().children {
            c.borrow_mut().text_input(text);
        }
    }

    /// Return true if the input is consumed.
    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        for c in &self.base().children {
            if c.borrow_mut().input(config, input) {
                return true;
            }
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        self.base_mut().update_self(delta_time);
        self.base().update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.base().render_children(&trans);
    }

    fn on_position_changed(&mut self) {}
    fn on_origin_changed(&mut self) {}
    fn on_size_changed(&mut self) {}

    fn get_size(&self) -> Vec2 {
        self.base().size()
    }

    fn get_rotation_size(&self) -> Vec2 {
        self.get_size()
    }

    fn get_opacity(&self) -> u8 {
        self.base().opacity
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.base_mut().opacity = opacity;
        for c in &self.base().children {
            c.borrow_mut().set_opacity(opacity);
        }
    }

    fn get_value(&self) -> String {
        String::new()
    }

    fn set_value(&mut self, _value: &str) {}

    /// What the screen reader says for this element of a menu row
    /// (Batocera's `ComponentList::saySelectedLine`: texts, sliders,
    /// switches and option lists); `None` for the other components. Only
    /// called while the reader is on.
    fn speech_text(&self) -> Option<String> {
        None
    }

    fn on_focus_gained(&mut self) {}
    fn on_focus_lost(&mut self) {}

    /// Batocera's virtual `setColor`, as its `ComponentList` calls it on
    /// the elements of the visible rows with a `batocera` menu theme (the
    /// text color, or the selected color on the selected row). Nothing by
    /// default; the menu controls recolor their text or tint their images,
    /// and only when the color changes.
    fn set_menu_color(&mut self, _color: u32) {}

    fn on_show(&mut self) {
        for c in &self.base().children {
            c.borrow_mut().on_show();
        }
    }

    fn on_hide(&mut self) {
        for c in &self.base().children {
            c.borrow_mut().on_hide();
        }
    }

    fn on_screen_saver_activate(&mut self) {
        for c in &self.base().children {
            c.borrow_mut().on_screen_saver_activate();
        }
    }

    fn on_screen_saver_deactivate(&mut self) {
        for c in &self.base().children {
            c.borrow_mut().on_screen_saver_deactivate();
        }
    }

    fn top_window(&mut self, is_top: bool) {
        for c in &self.base().children {
            c.borrow_mut().top_window(is_top);
        }
    }

    /// Default implementation handles `<pos>`, `<size>`, `<origin>`,
    /// `<rotation>`, `<rotationOrigin>`, `<zIndex>` and `<visible>`.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        Vec::new()
    }

    fn get_help_style(&mut self) -> HelpStyle {
        HelpStyle::new()
    }

    fn is_processing(&self) -> bool {
        self.base().is_processing
    }

    // non-virtual -----------------------------------------------------------

    fn id(&self) -> ComponentId {
        self.base().id()
    }

    fn get_position(&self) -> Vec3 {
        self.base().position
    }

    fn set_position(&mut self, x: f32, y: f32, z: f32) {
        self.base_mut().position = Vec3::new(x, y, z);
        self.on_position_changed();
    }

    fn set_position_v(&mut self, offset: Vec3) {
        self.set_position(offset.x, offset.y, offset.z);
    }

    fn get_origin(&self) -> Vec2 {
        self.base().origin
    }

    fn set_origin(&mut self, x: f32, y: f32) {
        self.base_mut().origin = Vec2::new(x, y);
        self.on_origin_changed();
    }

    fn set_origin_v(&mut self, origin: Vec2) {
        self.set_origin(origin.x, origin.y);
    }

    fn get_rotation_origin(&self) -> Vec2 {
        self.base().rotation_origin
    }

    fn set_rotation_origin(&mut self, x: f32, y: f32) {
        self.base_mut().rotation_origin = Vec2::new(x, y);
    }

    fn set_size(&mut self, w: f32, h: f32) {
        self.base_mut().set_size_raw(Vec2::new(w, h));
        self.on_size_changed();
    }

    fn set_size_v(&mut self, size: Vec2) {
        self.set_size(size.x, size.y);
    }

    fn get_rotation(&self) -> f32 {
        self.base().rotation
    }

    fn set_rotation(&mut self, rotation: f32) {
        self.base_mut().rotation = rotation;
    }

    fn set_rotation_degrees(&mut self, rotation: f32) {
        self.set_rotation(deg_to_rad(rotation));
    }

    fn get_scale(&self) -> f32 {
        self.base().scale
    }

    fn set_scale(&mut self, scale: f32) {
        self.base_mut().scale = scale;
    }

    fn get_z_index(&self) -> f32 {
        self.base().z_index
    }

    fn set_z_index(&mut self, z: f32) {
        self.base_mut().z_index = z;
    }

    fn get_default_z_index(&self) -> f32 {
        self.base().default_z_index
    }

    fn set_default_z_index(&mut self, z: f32) {
        self.base_mut().default_z_index = z;
    }

    fn is_visible(&self) -> bool {
        self.base().visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.base_mut().visible = visible;
    }

    fn get_center(&self) -> Vec2 {
        let size = self.get_size();
        let b = self.base();
        Vec2::new(
            b.position.x - size.x * b.origin.x + size.x / 2.0,
            b.position.y - size.y * b.origin.y + size.y / 2.0,
        )
    }

    /// `getTransform`.
    fn get_transform(&mut self) -> Transform {
        let rotation_size = self.get_rotation_size();
        self.base_mut().compute_transform(rotation_size)
    }

    /// `updateHelpPrompts`: ES walks up to the root and, if it is the top of
    /// the window stack, pushes its prompts. The window does exactly that
    /// once the current event has been dispatched.
    fn update_help_prompts(&mut self) {
        window::request_help_prompts_update();
    }
}

/// `GuiComponent::applyTheme`, callable from overrides that need to chain up
/// to the base implementation.
pub fn apply_theme_base<C: GuiComponent + ?Sized>(
    c: &mut C,
    theme: &Rc<ThemeData>,
    view: &str,
    element: &str,
    properties: u32,
) {
    use theme_flags::*;
    let scale = c.base().parent_size_or_screen();
    let Some(elem) = theme.get_element(view, element, "") else {
        return;
    };

    if properties & POSITION != 0 && elem.has("pos") {
        let d = elem.get_vec2("pos") * scale;
        c.set_position(d.x, d.y, 0.0);
    }
    if properties & SIZE != 0 && elem.has("size") {
        c.set_size_v(elem.get_vec2("size") * scale);
    }
    // position + size also implies origin
    if (properties & ORIGIN != 0 || (properties & POSITION != 0 && properties & SIZE != 0))
        && elem.has("origin")
    {
        c.set_origin_v(elem.get_vec2("origin"));
    }
    if properties & ROTATION != 0 {
        if elem.has("rotation") {
            c.set_rotation_degrees(elem.get_float("rotation"));
        }
        if elem.has("rotationOrigin") {
            let o = elem.get_vec2("rotationOrigin");
            c.set_rotation_origin(o.x, o.y);
        }
    }
    if properties & Z_INDEX != 0 && elem.has("zIndex") {
        c.set_z_index(elem.get_float("zIndex"));
    } else {
        let z = c.get_default_z_index();
        c.set_z_index(z);
    }
    if properties & VISIBLE != 0 && elem.has("visible") {
        c.set_visible(elem.get_bool("visible"));
    } else {
        c.set_visible(true);
    }
}

/// A plain `GuiComponent` with no behavior of its own (ES instantiates the
/// base class directly in a few places, e.g. as a spacer or container).
#[derive(Default)]
pub struct BasicComponent {
    pub base: GuiComponentBase,
}

impl GuiComponent for BasicComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_applies_origin_offset() {
        let mut c = BasicComponent::default();
        c.set_position(100.0, 50.0, 0.0);
        c.set_size(20.0, 10.0);
        c.set_origin(0.5, 0.5);
        let p = c.get_transform() * Vec3::ZERO;
        assert_eq!(p, Vec3::new(90.0, 45.0, 0.0));
    }

    #[test]
    fn child_sees_parent_size() {
        let mut parent = BasicComponent::default();
        parent.set_size(640.0, 480.0);
        let child = make(BasicComponent::default());
        parent.base_mut().add_child(child.clone());
        assert_eq!(
            child.borrow().base().parent_size(),
            Some(Vec2::new(640.0, 480.0))
        );
        parent.set_size(320.0, 240.0);
        assert_eq!(
            child.borrow().base().parent_size(),
            Some(Vec2::new(320.0, 240.0))
        );
    }

    #[test]
    fn sort_children_is_stable_by_z() {
        let mut parent = BasicComponent::default();
        let a = make(BasicComponent::default());
        let b = make(BasicComponent::default());
        let c = make(BasicComponent::default());
        a.borrow_mut().set_z_index(2.0);
        b.borrow_mut().set_z_index(1.0);
        c.borrow_mut().set_z_index(1.0);
        for x in [&a, &b, &c] {
            parent.base_mut().add_child(x.clone());
        }
        parent.base_mut().sort_children();
        let ids: Vec<_> = parent
            .base()
            .children
            .iter()
            .map(|x| x.borrow().id())
            .collect();
        assert_eq!(ids, vec![b.borrow().id(), c.borrow().id(), a.borrow().id()]);
    }
}
