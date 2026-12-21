//! What the `batocera` theme dialect adds to every themed component
//! (Batocera's `GuiComponent` additions: `applyTheme`'s new properties,
//! `getProperty` / `setProperty`, bindings, storyboards, themed children),
//! re-implemented from Batocera's behavior. See
//! `docs/porting/batocera-theme-rendering.md`.
//!
//! A component themed by a RetroPie theme never creates a [`ThemeExt`]:
//! it holds `None` (one pointer) and pays one test where it renders or
//! updates. The `batocera` parts of `applyTheme` only run for themes parsed
//! in the `batocera` dialect.
//!
//! Components taking part implement [`Themed`] and are registered with
//! [`register_kind`], which also registers them as theme extras
//! (`ThemeData::makeExtras`) and as themed children / item template
//! components. [`as_themed`] reaches the trait from a [`ComponentRef`].

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::storyboard_animator::StoryboardAnimator;
use super::system_status;
use crate::core::gui_component::{ComponentRef, GuiComponent};
use crate::core::math::{Transform, Vec2, Vec2i, Vec3, Vec4};
use crate::core::renderer;
use crate::core::theme_data::{
    self, AnimationValue, Binding, BindingSource, BoundValue, ElementPropertyType, ExtraMode,
    Storyboard, ThemeData, ThemeElement, element_map, theme_flags,
};

/// A property value (`ThemeData::ThemeElement::Property` with its type):
/// what bindings and storyboards read and write.
pub type PropValue = AnimationValue;

/// A bound property: its name and its expression.
pub type NamedBinding = (Cow<'static, str>, Arc<Binding>);

/// Batocera's per-component theme state, the `GuiComponent` members ES
/// does not have. Boxed and created only by the `batocera` dialect.
#[derive(Default)]
pub struct ThemeExt {
    /// The element type the component was themed with.
    pub element_type: &'static str,
    /// `mExtraType`.
    pub extra_mode: ExtraMode,
    /// `mPadding` in pixels (left, top, right, bottom).
    pub padding: Vec4,
    /// `mScreenOffset` in pixels.
    pub screen_offset: Vec2,
    /// `mClipRect` in screen pixels (x, y, w, h); all zero is none.
    pub clip_rect: Vec4,
    /// `mClipChildren`.
    pub clip_children: bool,
    /// `mScaleOrigin`.
    pub scale_origin: Vec2,
    /// `onclick`.
    pub click_action: String,
    /// The parent's client rectangle when the theme was applied (x, y, w,
    /// h): what normalized `pos` / `size` values are relative to.
    pub client: Vec4,
    /// `mBindingExpressions`: bound properties.
    pub bindings: Vec<NamedBinding>,
    /// `mStoryBoards`.
    pub storyboards: Vec<Arc<Storyboard>>,
    /// `mStoryboardAnimator`.
    pub animator: Option<Box<StoryboardAnimator>>,
    /// Themed children (`EXTRACHILDREN`), drawn in the client rectangle.
    pub children: Vec<ComponentRef>,
    /// `mShowing`.
    pub showing: bool,
    /// `mStoryBoardSound`.
    pub sound: String,
    /// A themed child (`EXTRACHILDREN`) or template element: without a
    /// size it fills its parent's client rectangle.
    pub is_child: bool,
}

impl std::fmt::Debug for ThemeExt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeExt")
            .field("element_type", &self.element_type)
            .field("extra_mode", &self.extra_mode)
            .field("bindings", &self.bindings.len())
            .field("storyboards", &self.storyboards.len())
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl ThemeExt {
    /// A state for a component of type `element_type`; image and video
    /// components scale around their top-left corner.
    pub fn new(element_type: &'static str) -> Self {
        let scale_origin = if matches!(element_type, "image" | "video" | "webimage") {
            Vec2::ZERO
        } else {
            Vec2::new(0.5, 0.5)
        };
        Self {
            element_type,
            scale_origin,
            client: screen_rect(),
            ..Self::default()
        }
    }

    /// `getClientRect` of a component of size `size`: its rectangle minus
    /// the padding.
    pub fn client_rect(&self, size: Vec2) -> Vec4 {
        Vec4::new(
            self.padding.x,
            self.padding.y,
            size.x - self.padding.x - self.padding.z,
            size.y - self.padding.y - self.padding.w,
        )
    }

    /// Batocera's transform additions to ES's (`getTransform`): the screen
    /// offset, and the scale around `scaleOrigin` instead of the position.
    /// Since translations commute, both fold into one translation applied
    /// before ES's own transform.
    pub fn pre_transform(&self, parent: &Transform, size: Vec2, scale: f32) -> Transform {
        let mut t = *parent;
        let mut d = Vec3::new(self.screen_offset.x, self.screen_offset.y, 0.0);
        if scale != 1.0 && self.scale_origin != Vec2::ZERO {
            d.x += size.x * self.scale_origin.x * (1.0 - scale);
            d.y += size.y * self.scale_origin.y * (1.0 - scale);
        }
        if d.x != 0.0 || d.y != 0.0 {
            t.translate(d);
        }
        t
    }

    /// `beginCustomClipRect`: pushes `clipRect` when set; true if pushed.
    pub fn begin_clip(&self) -> bool {
        let c = self.clip_rect;
        if c.z <= 0.0 && c.w <= 0.0 {
            return false;
        }
        renderer::push_clip_rect(
            Vec2i::new(c.x as i32, c.y as i32),
            Vec2i::new(c.z as i32, c.w as i32),
        );
        true
    }
}

/// The screen as a client rectangle.
fn screen_rect() -> Vec4 {
    Vec4::new(
        0.0,
        0.0,
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    )
}

/// A component taking part in the `batocera` theme dialect.
pub trait Themed: GuiComponent + AsThemedDyn {
    /// The Batocera state, `None` for components themed by RetroPie themes.
    fn theme_ext(&self) -> Option<&ThemeExt>;

    /// The slot holding it.
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>>;

    /// The element type this component is themed as (`getThemeTypeName`).
    fn theme_type(&self) -> &'static str;

    /// `getProperty`: a component property by name, `None` when unknown
    /// (`Property::Unknown`). Overrides handle their own properties and
    /// call [`get_shared_property`] for the others.
    fn get_property(&self, name: &str) -> Option<PropValue> {
        get_shared_property(self, name)
    }

    /// `setProperty`. Overrides handle their own properties and call
    /// [`set_shared_property`] for the others.
    fn set_property(&mut self, name: &str, value: &PropValue) {
        set_shared_property(self, name, value);
    }

    /// The component's own part of `applyTheme` (after
    /// `GuiComponent::applyTheme`) from an element: used for themed
    /// children and item templates, which have no view / element name.
    /// `scale` is the size normalized values are relative to.
    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    );

    /// `TextComponent::getBindingDefaults` (`emptyTextDefaults`).
    fn binding_defaults(&self) -> bool {
        false
    }

    /// Called after a binding pass changed properties (`StackPanel`
    /// re-lays out its children).
    fn on_bindings_updated(&mut self) {}

    /// The bound properties the component adds to its element's own
    /// (`mBindingExpressions` entries of its `applyTheme`): Batocera's
    /// `ImageComponent` binds its `<shader>`'s properties as `shader.*`.
    fn add_bindings(&self, _elem: &ThemeElement, _bindings: &mut Vec<NamedBinding>) {}

    /// `onPaddingChanged`: the padding changed (theme, storyboard or
    /// binding). Batocera's `NinePatchComponent` rebuilds its vertices.
    fn on_padding_changed(&mut self) {}

    /// The Batocera state, created on first use.
    fn ext_mut(&mut self) -> &mut ThemeExt {
        let element_type = self.theme_type();
        self.theme_ext_slot()
            .get_or_insert_with(|| Box::new(ThemeExt::new(element_type)))
    }
}

// Registry -----------------------------------------------------------------

/// Reaches [`Themed`] on a component of one concrete type.
type Caster = fn(&mut dyn GuiComponent) -> Option<&mut dyn Themed>;
type RefCaster = fn(&dyn GuiComponent) -> Option<&dyn Themed>;

/// A component type of the `batocera` dialect.
#[derive(Clone, Copy)]
struct Kind {
    type_name: &'static str,
    create: theme_data::ExtraFactory,
}

thread_local! {
    static KINDS: RefCell<Vec<Kind>> = const { RefCell::new(Vec::new()) };
    static CASTERS: RefCell<Vec<(Caster, RefCaster)>> = const { RefCell::new(Vec::new()) };
}

fn cast<T: Themed>(c: &mut dyn GuiComponent) -> Option<&mut dyn Themed> {
    (*c).as_any_mut()
        .downcast_mut::<T>()
        .map(|t| t as &mut dyn Themed)
}

fn cast_ref<T: Themed>(c: &dyn GuiComponent) -> Option<&dyn Themed> {
    (*c).as_any().downcast_ref::<T>().map(|t| t as &dyn Themed)
}

/// Makes [`as_themed`] know the component type `T`.
pub fn register_type<T: Themed>() {
    CASTERS.with(|c| {
        let mut c = c.borrow_mut();
        let entry: (Caster, RefCaster) = (cast::<T>, cast_ref::<T>);
        if !c.iter().any(|(a, _)| std::ptr::fn_addr_eq(*a, entry.0)) {
            c.push(entry);
        }
    });
}

/// Registers the component created for elements of `type_name`: as a
/// theme extra (`makeExtras`) and as a themed child / template component
/// (`ThemeData::createExtraComponent`).
pub fn register_kind<T: Themed>(type_name: &'static str, create: theme_data::ExtraFactory) {
    register_type::<T>();
    theme_data::register_extra_factory(type_name, create);
    KINDS.with(|k| {
        let mut k = k.borrow_mut();
        match k.iter_mut().find(|kind| kind.type_name == type_name) {
            Some(kind) => kind.create = create,
            None => k.push(Kind { type_name, create }),
        }
    });
}

/// `ThemeData::createExtraComponent`: a new component for an element type,
/// `None` when no component handles it.
pub fn create_component(type_name: &str) -> Option<ComponentRef> {
    let create = KINDS.with(|k| {
        k.borrow()
            .iter()
            .find(|kind| kind.type_name == type_name)
            .map(|kind| kind.create)
    })?;
    Some(create())
}

/// `dynamic_cast` to [`Themed`].
pub fn as_themed(c: &mut dyn GuiComponent) -> Option<&mut dyn Themed> {
    CASTERS.with(move |casters| {
        for (caster, _) in casters.borrow().iter() {
            // probe with a reborrow: only the matching type succeeds
            if caster(&mut *c).is_some() {
                return caster(c);
            }
        }
        None
    })
}

/// `dynamic_cast` to [`Themed`] (shared).
pub fn as_themed_ref(c: &dyn GuiComponent) -> Option<&dyn Themed> {
    CASTERS.with(move |casters| casters.borrow().iter().find_map(|(_, caster)| caster(c)))
}

// Shared properties ----------------------------------------------------------

/// The type of a property of an element type in the `batocera` map
/// (including the base type's properties).
pub fn property_type(element_type: &str, prop: &str) -> Option<ElementPropertyType> {
    element_map::find_element_type(element_type)
        .and_then(|(_, map)| element_map::find_property(map, prop))
        .or_else(|| element_map::find_property_from_base_class(element_type, prop))
        .map(|(_, ty)| ty)
}

fn screen_scale() -> Vec2 {
    Vec2::new(
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    )
}

/// `GuiComponent::getProperty`.
pub fn get_shared_property<C: Themed + ?Sized>(c: &C, name: &str) -> Option<PropValue> {
    let ext = c.theme_ext();
    let client = ext.map_or_else(screen_rect, |e| e.client);
    let scale = Vec2::new(client.z, client.w);
    let screen = screen_scale();
    let base = c.base();
    let pos = base.position;
    let size = c.get_size();
    let div = |a: f32, b: f32| if b != 0.0 { a / b } else { 0.0 };
    Some(match name {
        "pos" => PropValue::Pair(Vec2::new(
            div(pos.x - client.x, scale.x),
            div(pos.y - client.y, scale.y),
        )),
        "x" => PropValue::Float(div(pos.x - client.x, scale.x)),
        "y" => PropValue::Float(div(pos.y - client.y, scale.y)),
        "size" => PropValue::Pair(Vec2::new(div(size.x, scale.x), div(size.y, scale.y))),
        "w" => PropValue::Float(div(size.x, scale.x)),
        "h" => PropValue::Float(div(size.y, scale.y)),
        "origin" => PropValue::Pair(base.origin),
        "rotation" => PropValue::Float(base.rotation.to_degrees()),
        "rotationOrigin" => PropValue::Pair(base.rotation_origin),
        "opacity" => PropValue::Float(f32::from(c.get_opacity()) / 255.0),
        "zIndex" => PropValue::Float(base.z_index),
        "scale" => PropValue::Float(base.scale),
        "padding" => PropValue::Rect(ext.map_or(Vec4::default(), |e| e.padding)),
        "scaleOrigin" => PropValue::Pair(ext.map_or(Vec2::new(0.5, 0.5), |e| e.scale_origin)),
        "offset" => {
            let o = ext.map_or(Vec2::ZERO, |e| e.screen_offset);
            PropValue::Pair(Vec2::new(div(o.x, screen.x), div(o.y, screen.y)))
        }
        "offsetX" => PropValue::Float(div(ext.map_or(0.0, |e| e.screen_offset.x), screen.x)),
        "offsetY" => PropValue::Float(div(ext.map_or(0.0, |e| e.screen_offset.y), screen.y)),
        "clipRect" => {
            let r = ext.map_or(Vec4::default(), |e| e.clip_rect);
            PropValue::Rect(Vec4::new(
                div(r.x, screen.x),
                div(r.y, screen.y),
                div(r.z, screen.x),
                div(r.w, screen.y),
            ))
        }
        "sound" => PropValue::Str(ext.map_or(String::new(), |e| e.sound.clone())),
        "visible" => PropValue::Bool(c.is_visible()),
        _ => return None,
    })
}

/// `GuiComponent::setProperty`.
pub fn set_shared_property<C: Themed + ?Sized>(c: &mut C, name: &str, value: &PropValue) {
    let client = c.theme_ext().map_or_else(screen_rect, |e| e.client);
    let scale = Vec2::new(client.z, client.w);
    let screen = screen_scale();
    match value {
        PropValue::Pair(v) => match name {
            "pos" => c.set_position(client.x + v.x * scale.x, client.y + v.y * scale.y, 0.0),
            "size" => c.set_size(v.x * scale.x, v.y * scale.y),
            "origin" => c.set_origin(v.x, v.y),
            "rotationOrigin" => c.set_rotation_origin(v.x, v.y),
            "scaleOrigin" => c.ext_mut().scale_origin = *v,
            "offset" => c.ext_mut().screen_offset = Vec2::new(v.x * screen.x, v.y * screen.y),
            _ => {}
        },
        PropValue::Float(f) => {
            let f = *f;
            match name {
                "x" => {
                    let y = c.get_position().y;
                    c.set_position(client.x + f * scale.x, y, 0.0);
                }
                "y" => {
                    let x = c.get_position().x;
                    c.set_position(x, client.y + f * scale.y, 0.0);
                }
                "w" => {
                    let h = c.base().size().y;
                    c.set_size(f * scale.x, h);
                }
                "h" => {
                    let w = c.base().size().x;
                    c.set_size(w, f * scale.y);
                }
                "rotation" => c.set_rotation_degrees(f),
                "zIndex" => c.set_z_index(f),
                "opacity" => c.set_opacity((f * 255.0).clamp(0.0, 255.0) as u8),
                "scale" => c.set_scale(f),
                "offsetX" => c.ext_mut().screen_offset.x = f * screen.x,
                "offsetY" => c.ext_mut().screen_offset.y = f * screen.y,
                _ => {}
            }
        }
        PropValue::Rect(r) => match name {
            "clipRect" => {
                c.ext_mut().clip_rect = Vec4::new(
                    r.x * screen.x,
                    r.y * screen.y,
                    r.z * screen.x,
                    r.w * screen.y,
                );
            }
            // `setPadding`: `onPaddingChanged` when it changes
            "padding" if c.theme_ext().is_none_or(|e| e.padding != *r) => {
                c.ext_mut().padding = *r;
                c.on_padding_changed();
            }
            _ => {}
        },
        PropValue::Bool(b) => {
            if name == "visible" {
                c.set_visible(*b);
            }
        }
        PropValue::Str(s) => {
            if name == "sound" && c.theme_ext().is_none_or(|e| &e.sound != s) {
                c.ext_mut().sound = s.clone();
                if !s.is_empty() {
                    crate::core::sound::Sound::get(s).play();
                }
            }
        }
        PropValue::Color(_) => {}
    }
}

/// `GuiComponent::applyTheme`'s Batocera part, after ES's
/// (`apply_theme_base`) and the component's own: the new shared
/// properties, bindings, storyboards and themed children. Only call it for
/// themes of the `batocera` dialect.
pub fn apply_shared<C: Themed + ?Sized>(
    c: &mut C,
    theme: &Rc<ThemeData>,
    elem: &ThemeElement,
    properties: u32,
) {
    use theme_flags::*;

    let element_type = c.theme_type();
    let ext = c.ext_mut();
    ext.element_type = element_type;
    ext.extra_mode = elem.extra_mode();
    let client = ext.client;
    let scale = Vec2::new(client.z, client.w);
    let screen = screen_scale();

    if properties & POSITION != 0 && elem.has("x") {
        let y = c.get_position().y;
        c.set_position(elem.get_float("x") * scale.x + client.x, y, 0.0);
    }
    if properties & POSITION != 0 && elem.has("y") {
        let x = c.get_position().x;
        c.set_position(x, elem.get_float("y") * scale.y + client.y, 0.0);
    }
    if properties & SIZE != 0 && elem.has("w") {
        let h = c.base().size().y;
        c.set_size(elem.get_float("w") * scale.x, h);
    }
    if properties & SIZE != 0 && elem.has("h") {
        let w = c.base().size().x;
        c.set_size(w, elem.get_float("h") * scale.y);
    }

    if elem.has("padding") {
        let p = elem.get_vec4("padding");
        c.ext_mut().padding =
            if p.x.abs() < 1.0 && p.y.abs() < 1.0 && p.z.abs() < 1.0 && p.w.abs() < 1.0 {
                Vec4::new(p.x * scale.x, p.y * scale.y, p.z * scale.x, p.w * scale.y)
            } else {
                // Pixel size
                p
            };
    }

    if properties & ROTATION != 0 {
        if elem.has("scale") {
            c.set_scale(elem.get_float("scale"));
        }
        if elem.has("scaleOrigin") {
            c.ext_mut().scale_origin = elem.get_vec2("scaleOrigin");
        }
    }

    if elem.has("opacity") {
        c.set_opacity((elem.get_float("opacity") * 255.0).clamp(0.0, 255.0) as u8);
    }

    if properties & POSITION != 0 {
        if elem.has("offset") {
            let o = elem.get_vec2("offset");
            c.ext_mut().screen_offset = Vec2::new(o.x * screen.x, o.y * screen.y);
        }
        if elem.has("offsetX") {
            c.ext_mut().screen_offset.x = elem.get_float("offsetX") * screen.x;
        }
        if elem.has("offsetY") {
            // Batocera quirk kept: relative to the parent's height, while
            // `offset` and `offsetX` are relative to the screen
            c.ext_mut().screen_offset.y = elem.get_float("offsetY") * scale.y;
        }
    }

    let clip = if properties & POSITION != 0 && elem.has("clipRect") {
        let r = elem.get_vec4("clipRect");
        Vec4::new(
            r.x * screen.x,
            r.y * screen.y,
            r.z * screen.x,
            r.w * screen.y,
        )
    } else {
        Vec4::default()
    };
    let ext = c.ext_mut();
    ext.clip_rect = clip;

    if elem.has("clipChildren") {
        ext.clip_children = elem.get_bool("clipChildren");
    }

    ext.click_action = if elem.has("onclick") {
        elem.get_string("onclick").to_owned()
    } else {
        String::new()
    };

    let mut bindings: Vec<NamedBinding> = elem
        .bindings()
        .map(|(name, b)| (Cow::Owned(name.to_owned()), b.clone()))
        .collect();
    c.add_bindings(elem, &mut bindings);
    c.ext_mut().bindings = bindings;
    if elem.has("padding") {
        c.on_padding_changed();
    }

    apply_storyboard(c, elem, "");
    load_themed_children(c, theme, elem);
}

/// `applyStoryboard(elem, name)`: takes the element's storyboards and
/// selects the one of `name` (created paused; `onShow` starts it).
pub fn apply_storyboard<C: Themed + ?Sized>(c: &mut C, elem: &ThemeElement, name: &str) -> bool {
    if let Some(mut animator) = c.ext_mut().animator.take() {
        animator.reset(c.as_themed_dyn(), 0, true);
    }
    c.ext_mut().storyboards = elem.storyboards().to_vec();
    select_storyboard(c, name)
}

/// Upcast helper: `&mut C` as `&mut dyn Themed` for generic code.
pub trait AsThemedDyn {
    fn as_themed_dyn(&mut self) -> &mut dyn Themed;
}

impl<T: Themed> AsThemedDyn for T {
    fn as_themed_dyn(&mut self) -> &mut dyn Themed {
        self
    }
}

/// `selectStoryboard`: makes the storyboard of event `name` current
/// (paused); false when the component has none.
pub fn select_storyboard<C: Themed + ?Sized>(c: &mut C, name: &str) -> bool {
    let Some(ext) = c.theme_ext() else {
        return false;
    };
    if ext.animator.as_ref().is_some_and(|a| a.name() == name) {
        return true;
    }
    let Some(sb) = ext.storyboards.iter().find(|sb| sb.event == name).cloned() else {
        return false;
    };
    if let Some(mut old) = c.ext_mut().animator.take() {
        old.reset(c.as_themed_dyn(), 0, true);
    }
    c.ext_mut().animator = Some(Box::new(StoryboardAnimator::new(sb)));
    true
}

/// `startStoryboard`: (re)starts the current storyboard.
pub fn start_storyboard<C: Themed + ?Sized>(c: &mut C) {
    let Some(mut animator) = c.theme_ext_slot().as_mut().and_then(|e| e.animator.take()) else {
        return;
    };
    animator.reset(c.as_themed_dyn(), 0, true);
    restore_animator(c, animator);
}

/// `pauseStoryboard`.
pub fn pause_storyboard<C: Themed + ?Sized>(c: &mut C) {
    if let Some(a) = c
        .theme_ext_slot()
        .as_mut()
        .and_then(|e| e.animator.as_mut())
    {
        a.pause();
    }
}

/// `deselectStoryboard(restoreInitialProperties)`.
pub fn deselect_storyboard<C: Themed + ?Sized>(c: &mut C, restore_initial_properties: bool) {
    let Some(mut animator) = c.theme_ext_slot().as_mut().and_then(|e| e.animator.take()) else {
        return;
    };
    if !restore_initial_properties {
        animator.clear_initial_properties();
    }
    animator.stop(c.as_themed_dyn());
    animator.reset(c.as_themed_dyn(), 0, true);
    animator.pause();
}

/// `isStoryBoardRunning(name)` (empty: any).
pub fn is_storyboard_running<C: Themed + ?Sized>(c: &C, name: &str) -> bool {
    c.theme_ext()
        .and_then(|e| e.animator.as_ref())
        .is_some_and(|a| a.is_running() && (name.is_empty() || a.name() == name))
}

fn restore_animator<C: Themed + ?Sized>(c: &mut C, animator: Box<StoryboardAnimator>) {
    if let Some(ext) = c.theme_ext_slot().as_mut()
        && ext.animator.is_none()
    {
        ext.animator = Some(animator);
    }
}

/// `updateSelf`'s storyboard part: advances the running storyboard. One
/// test when the component has no Batocera state.
#[inline]
pub fn update_storyboard<C: Themed + ?Sized>(c: &mut C, delta_time: i32) {
    let Some(ext) = c.theme_ext_slot().as_mut() else {
        return;
    };
    let Some(mut animator) = ext.animator.take() else {
        return;
    };
    if animator.is_running() {
        animator.update(c.as_themed_dyn(), delta_time);
    }
    restore_animator(c, animator);
}

/// `onShow`'s storyboard part: (re)starts the selected storyboard.
pub fn on_show<C: Themed + ?Sized>(c: &mut C) {
    let Some(ext) = c.theme_ext_slot().as_mut() else {
        return;
    };
    ext.showing = true;
    start_storyboard(c);
    for child in c.theme_ext().map_or(Vec::new(), |e| e.children.clone()) {
        child.borrow_mut().on_show();
    }
}

/// `onHide`'s storyboard part: pauses it.
pub fn on_hide<C: Themed + ?Sized>(c: &mut C) {
    let Some(ext) = c.theme_ext_slot().as_mut() else {
        return;
    };
    ext.showing = false;
    if let Some(a) = ext.animator.as_mut() {
        a.pause();
    }
    for child in c.theme_ext().map_or(Vec::new(), |e| e.children.clone()) {
        child.borrow_mut().on_hide();
    }
}

// Themed children -------------------------------------------------------------

/// `loadThemedChildren`: creates the components of the element's child
/// elements (shaders and item templates excluded), laid out in the
/// component's client rectangle (default `pos 0 0`, `size 1 1`).
pub fn load_themed_children<C: Themed + ?Sized>(
    c: &mut C,
    theme: &Rc<ThemeData>,
    elem: &ThemeElement,
) {
    let size = c.get_size();
    let ext = c.ext_mut();
    ext.children.clear();
    let client = ext.client_rect(size);
    let mut children = Vec::new();
    for (key, child) in elem.children() {
        if matches!(child.r#type, "shader" | "menuShader" | "fadeShader")
            || child.extra_mode() == ExtraMode::Template
        {
            continue;
        }
        let Some(comp) = create_component(child.r#type) else {
            log::debug!(
                "ThemeData::createExtraComponent: no component for child \"{key}\" of type \"{}\"",
                child.r#type
            );
            continue;
        };
        apply_child(&comp, theme, child, client);
        children.push(comp);
    }
    // sortChildren: stable by z-index
    children.sort_by(|a, b| {
        a.borrow()
            .get_z_index()
            .total_cmp(&b.borrow().get_z_index())
    });
    c.ext_mut().children = children;
}

/// `ThemeData::applySelfTheme` on a child component: ES's base properties
/// relative to the parent's client rectangle `client` (x, y, w, h), the
/// component's own and Batocera's.
pub fn apply_child(comp: &ComponentRef, theme: &Rc<ThemeData>, elem: &ThemeElement, client: Vec4) {
    let mut c = comp.borrow_mut();
    let Some(t) = as_themed(&mut *c) else {
        return;
    };
    t.ext_mut().client = client;
    t.ext_mut().extra_mode = ExtraMode::Normal;
    t.ext_mut().is_child = true;
    apply_element_with_base(t, theme, elem, theme_flags::ALL, client);
}

/// ES's `GuiComponent::applyTheme` from an element and a client rectangle
/// (default `pos 0 0` and `size 1 1` like Batocera's children), then the
/// component's own part and Batocera's.
pub fn apply_element_with_base(
    t: &mut dyn Themed,
    theme: &Rc<ThemeData>,
    elem: &ThemeElement,
    properties: u32,
    client: Vec4,
) {
    use theme_flags::*;
    let scale = Vec2::new(client.z, client.w);
    let has_pos = elem.has("pos") || elem.has("x") || elem.has("y");
    let has_size = ["size", "minSize", "maxSize", "w", "h"]
        .iter()
        .any(|p| elem.has(p));

    if properties & POSITION != 0 {
        let p = if elem.has("pos") {
            elem.get_vec2("pos")
        } else {
            Vec2::ZERO
        };
        if elem.has("pos") || !has_pos {
            t.set_position(p.x * scale.x + client.x, p.y * scale.y + client.y, 0.0);
        }
    }
    if properties & SIZE != 0 && (elem.has("size") || !has_size) {
        let s = if elem.has("size") {
            elem.get_vec2("size")
        } else {
            Vec2::new(1.0, 1.0)
        };
        t.set_size(s.x * scale.x, s.y * scale.y);
    }
    if (properties & ORIGIN != 0 || (properties & POSITION != 0 && properties & SIZE != 0))
        && elem.has("origin")
    {
        t.set_origin_v(elem.get_vec2("origin"));
    }
    if properties & ROTATION != 0 {
        if elem.has("rotation") {
            t.set_rotation_degrees(elem.get_float("rotation"));
        }
        if elem.has("rotationOrigin") {
            let o = elem.get_vec2("rotationOrigin");
            t.set_rotation_origin(o.x, o.y);
        }
    }
    if properties & Z_INDEX != 0 && elem.has("zIndex") {
        t.set_z_index(elem.get_float("zIndex"));
    } else {
        let z = t.get_default_z_index();
        t.set_z_index(z);
    }
    if properties & VISIBLE != 0 && elem.has("visible") {
        t.set_visible(elem.get_bool("visible"));
    } else {
        t.set_visible(true);
    }

    t.apply_element(theme, elem, properties, scale);
    apply_shared(t, theme, elem, properties);
}

/// Renders themed children (in the client rectangle; `clipChildren`
/// clips them to the component).
pub fn render_children(ext: &ThemeExt, trans: &Transform, size: Vec2) {
    if ext.children.is_empty() {
        return;
    }
    let clip = ext.clip_children;
    if clip {
        push_clip_of(trans, size);
    }
    for child in &ext.children {
        let mut c = child.borrow_mut();
        if c.is_visible() {
            c.render(trans);
        }
    }
    if clip {
        renderer::pop_clip_rect();
    }
}

/// Pushes the screen rectangle of a component of size `size` drawn with
/// `trans` as clip rectangle (`Renderer::getScreenRect`).
pub fn push_clip_of(trans: &Transform, size: Vec2) {
    let a = trans.apply(Vec3::ZERO);
    let b = trans.apply(Vec3::new(size.x, size.y, 0.0));
    let (x0, y0) = (a.x.min(b.x).round(), a.y.min(b.y).round());
    let (x1, y1) = (a.x.max(b.x).round(), a.y.max(b.y).round());
    renderer::push_clip_rect(
        Vec2i::new(x0 as i32, y0 as i32),
        Vec2i::new(((x1 - x0) as i32).max(1), ((y1 - y0) as i32).max(1)),
    );
}

/// Updates themed children.
pub fn update_children(ext: &ThemeExt, delta_time: i32) {
    for child in &ext.children {
        child.borrow_mut().update(delta_time);
    }
}

// Bindings ---------------------------------------------------------------------

/// The `global` and `settings` namespaces Batocera resolves after the
/// bound item (`GlobalBinding`, `SettingsBinding`).
pub struct WithGlobals<'a>(pub &'a dyn BindingSource);

impl BindingSource for WithGlobals<'_> {
    fn has_item(&self) -> bool {
        self.0.has_item()
    }

    fn get(&self, namespace: &str, path: &str) -> Option<BoundValue> {
        match namespace {
            "global" => global_value(path),
            "settings" => {
                let env = theme_data::environment();
                env.setting(path).map(BoundValue::Str)
            }
            _ => self.0.get(namespace, path),
        }
    }

    fn translate(&self, text: &str) -> String {
        self.0.translate(text)
    }
}

/// `global.netplay` on a Batocera installation.
fn netplay_enabled() -> bool {
    crate::core::installation::is_batocera()
        && crate::core::system_conf::get_bool("global.netplay", false)
}

/// `{global:ip}` (upstream 44d7861a): the address
/// ([`system_status::ip_address`]), and the views' bound extras bound
/// again when it changes.
///
/// Free when unused: the kernel's network change reports (a netlink
/// socket the main loop's wait watches, [`system_status::events`]) are
/// opened the first time a theme binds the value, where Batocera's
/// watcher thread polls the address every few seconds. Each report reads
/// the address again (one netlink request); only a different address
/// bumps [`generation`], which the views compare on their update
/// ([`BoundComponents::is_stale`]). The socket stays open once opened.
pub mod global_ip {
    use std::cell::Cell;

    use super::system_status;

    thread_local! {
        /// Bumped when a global value bound by a theme changed.
        static GENERATION: Cell<u32> = const { Cell::new(0) };
        /// The change reports were asked for (opened or not).
        static WATCHED: Cell<bool> = const { Cell::new(false) };
        #[cfg(all(target_os = "linux", not(test)))]
        static WATCH: std::cell::RefCell<Option<crate::core::wait_fds::Watch>> =
            const { std::cell::RefCell::new(None) };
    }

    /// The value of `{global:ip}`; the first call watches the network.
    #[must_use]
    pub fn value() -> String {
        if !WATCHED.with(|w| w.replace(true)) {
            watch();
        }
        system_status::ip_address().unwrap_or_default()
    }

    /// The generation of the global values (see the module docs).
    pub fn generation() -> u32 {
        GENERATION.with(Cell::get)
    }

    /// The network changed: the address is read again, the views bind
    /// their extras again when it differs.
    pub fn on_network_change() {
        let before = system_status::ip_address();
        if system_status::ip_address_now() != before {
            // (the watch's callback runs at the start of a frame: the
            // views' update of that frame binds again)
            GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
        }
    }

    #[cfg(all(target_os = "linux", not(test)))]
    fn watch() {
        use system_status::events;
        match events::route_socket() {
            Ok(fd) => {
                let watch = crate::core::wait_fds::watch(fd, events::route_filter, |_failed| {
                    on_network_change();
                });
                WATCH.with_borrow_mut(|w| *w = Some(watch));
            }
            Err(e) => log::warn!("No network change reports ({e}): {{global:ip}} not refreshed"),
        }
    }

    /// A changed global value, for the tests.
    #[cfg(test)]
    pub fn bump_for_test() {
        GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
    }

    /// (the tests call [`on_network_change`] themselves)
    #[cfg(any(not(target_os = "linux"), test))]
    fn watch() {}
}

/// `GlobalBinding::getProperty`.
fn global_value(name: &str) -> Option<BoundValue> {
    let env = theme_data::environment();
    let (w, h) = (renderer::get_screen_width(), renderer::get_screen_height());
    Some(match name {
        "help" => BoundValue::Bool(env.show_help_prompts),
        "clock" => BoundValue::Bool(env.draw_clock),
        "architecture" => BoundValue::Str(env.arch.clone()),
        "screenWidth" | "width" => BoundValue::Int(i64::from(w)),
        "screenHeight" | "height" => BoundValue::Int(i64::from(h)),
        "screenRatio" | "ratio" => BoundValue::Float(if h != 0 {
            f64::from(w) / f64::from(h)
        } else {
            0.0
        }),
        "vertical" => BoundValue::Bool(h > w),
        "battery" => BoundValue::Bool(system_status::battery().has_battery),
        "batteryLevel" => BoundValue::Int(i64::from(system_status::battery().level)),
        "network" => BoundValue::Bool(system_status::network_connected()),
        // upstream 44d7861a: refreshed when the network changes
        "ip" => BoundValue::Str(global_ip::value()),
        // values of features MiSTerStation does not have at this layer
        "cheevos" => BoundValue::Bool(false),
        "cheevosUser" => BoundValue::Str(String::new()),
        // netplay: Batocera's values on a Batocera installation (its
        // `global.netplay`), not supported elsewhere
        "netplay.username" => BoundValue::Str(if netplay_enabled() {
            crate::core::system_conf::get("global.netplay.nickname")
        } else {
            String::new()
        }),
        // Batocera quirk kept: a string
        "netplay" => BoundValue::Str(if netplay_enabled() { "true" } else { "false" }.to_owned()),
        _ => return None,
    })
}

/// `BindingManager::updateBindings(comp, bindable, recursive)`: resolves
/// the component's bound properties (and its storyboards' `enabled`
/// expressions) for the item of `src`, then its themed children's.
/// Built-in elements are never bound. Nothing is evaluated per frame.
pub fn update_bindings(comp: &ComponentRef, src: &dyn BindingSource) {
    let src = WithGlobals(src);
    update_bindings_with(comp, &src);
}

fn update_bindings_with(comp: &ComponentRef, src: &dyn BindingSource) {
    let children = {
        let mut c = comp.borrow_mut();
        let Some(t) = as_themed(&mut *c) else {
            return;
        };
        let Some(ext) = t.theme_ext() else {
            return;
        };
        if ext.extra_mode == ExtraMode::None {
            return;
        }
        let element_type = ext.element_type;
        let bindings = ext.bindings.clone();
        let show_defaults = t.binding_defaults();
        for (name, binding) in &bindings {
            // Batocera takes the type of the component's property
            // (`getProperty(name).type`): the element map's for the
            // properties it lists, the component's for the others (the
            // image's `shader.*`)
            let ty = property_type(element_type, name).or_else(|| {
                Some(match t.get_property(name)? {
                    PropValue::Float(_) => ElementPropertyType::Float,
                    PropValue::Color(_) => ElementPropertyType::Color,
                    PropValue::Str(_) => ElementPropertyType::String,
                    PropValue::Bool(_) => ElementPropertyType::Boolean,
                    PropValue::Pair(_) | PropValue::Rect(_) => return None,
                })
            });
            let Some(ty) = ty else {
                continue;
            };
            use ElementPropertyType as T;
            let value = match ty {
                T::String | T::Path => PropValue::Str(binding.resolve_string(src, show_defaults)),
                T::Float | T::ResolutionFloat => {
                    PropValue::Float(binding.resolve_float(src) as f32)
                }
                T::Color => PropValue::Color(binding.resolve_uint(src)),
                T::Boolean => PropValue::Bool(binding.resolve_bool(src)),
                _ => continue,
            };
            t.set_property(name, &value);
        }

        // Storyboards: bindings on the `enabled` property
        if let Some(ext) = t.theme_ext_slot().as_mut()
            && let Some(animator) = ext.animator.as_mut()
        {
            let sb = animator.storyboard().clone();
            for (i, anim) in sb.animations.iter().enumerate() {
                if let Some(b) = &anim.enabled_binding {
                    animator.set_enabled(i, b.resolve_bool(src));
                }
            }
        }
        if !bindings.is_empty() {
            t.on_bindings_updated();
        }
        t.theme_ext().map_or(Vec::new(), |e| e.children.clone())
    };
    for child in &children {
        update_bindings_with(child, src);
    }
    if !children.is_empty() {
        let mut c = comp.borrow_mut();
        if let Some(t) = as_themed(&mut *c) {
            t.on_bindings_updated();
        }
    }
}

/// Whether a component (or one of its themed children) has bindings.
pub fn has_bindings(comp: &ComponentRef) -> bool {
    let c = comp.borrow();
    let Some(t) = as_themed_ref(&*c) else {
        return false;
    };
    let Some(ext) = t.theme_ext() else {
        return false;
    };
    !ext.bindings.is_empty()
        || ext
            .storyboards
            .iter()
            .any(|sb| sb.animations.iter().any(|a| a.enabled_binding.is_some()))
        || ext.children.iter().any(has_bindings)
}

/// The components of a view a cursor change must re-bind: built once when
/// the view is themed, so a cursor change visits only bound components
/// (Batocera walks every extra).
#[derive(Default)]
pub struct BoundComponents(Vec<ComponentRef>, std::cell::Cell<u32>);

impl BoundComponents {
    /// Keeps the components (extras) that have bindings.
    pub fn collect(comps: &[ComponentRef]) -> Self {
        Self(
            comps.iter().filter(|c| has_bindings(c)).cloned().collect(),
            std::cell::Cell::new(global_ip::generation()),
        )
    }

    /// Re-binds them to the item of `src` (a cursor change).
    pub fn update(&self, src: &dyn BindingSource) {
        self.1.set(global_ip::generation());
        for c in &self.0 {
            update_bindings(c, src);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a global value they may show changed since they were last
    /// bound (`{global:ip}`, upstream 44d7861a): the views bind them again
    /// on their update. Two thread-local reads, false without components.
    pub fn is_stale(&self) -> bool {
        !self.0.is_empty() && self.1.get() != global_ip::generation()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

// Item templates ----------------------------------------------------------------

/// Instantiates an `<itemTemplate>` (a `control` tree) as a container of
/// size `size` whose children are the template's elements, for one item
/// of a list, grid or carousel. Bind it with [`update_bindings`] and play
/// its `activate` / `deactivate` storyboards with
/// [`handle_template_storyboard`].
pub fn instantiate_template(
    theme: &Rc<ThemeData>,
    template: &ThemeElement,
    size: Vec2,
) -> Option<ComponentRef> {
    let comp = create_component("container")?;
    {
        let mut c = comp.borrow_mut();
        let t = as_themed(&mut *c)?;
        t.set_size(size.x, size.y);
        t.ext_mut().extra_mode = ExtraMode::Template;
        t.ext_mut().client = Vec4::new(0.0, 0.0, size.x, size.y);
        apply_storyboard(t, template, "");
        load_themed_children(t, theme, template);
    }
    Some(comp)
}

/// The themed children of an item template instance.
fn template_children(comp: &ComponentRef) -> Vec<ComponentRef> {
    let c = comp.borrow();
    as_themed_ref(&*c)
        .and_then(|t| t.theme_ext())
        .map_or(Vec::new(), |e| e.children.clone())
}

/// `CarouselItemTemplate::selectStoryboard(name)`: selects the storyboard
/// of event `name` on an item template instance and its themed children;
/// false when none has one.
pub fn select_template_storyboard(comp: &ComponentRef, name: &str) -> bool {
    let mut selected = false;
    for child in template_children(comp) {
        selected |= select_template_storyboard(&child, name);
    }
    let own = {
        let mut c = comp.borrow_mut();
        as_themed(&mut *c).is_some_and(|t| select_storyboard(t, name))
    };
    own || selected
}

/// `CarouselItemTemplate::startStoryboard()`: (re)starts the selected
/// storyboards of an item template instance and its themed children.
pub fn start_template_storyboard(comp: &ComponentRef) {
    for child in template_children(comp) {
        start_template_storyboard(&child);
    }
    let mut c = comp.borrow_mut();
    if let Some(t) = as_themed(&mut *c) {
        start_storyboard(t);
    }
}

/// `CarouselItemTemplate::playDefaultActivationStoryboard(activation)`:
/// plays `activate` (or `deactivate`), else the default storyboard, on an
/// item template instance, and applies its first frame (`update(0)`).
pub fn play_template_activation(comp: &ComponentRef, activation: bool) {
    let event = if activation { "activate" } else { "deactivate" };
    if select_template_storyboard(comp, event) || select_template_storyboard(comp, "") {
        start_template_storyboard(comp);
        comp.borrow_mut().update(0);
    }
}

/// `GuiComponent::enumerateExtraChildrens()` of an item template
/// instance: its themed children at any depth, a hidden child and what it
/// holds left out.
pub fn template_extra_children(comp: &ComponentRef) -> Vec<ComponentRef> {
    let mut out = Vec::new();
    let mut stack = vec![comp.clone()];
    while let Some(current) = stack.pop() {
        for child in template_children(&current) {
            if !child.borrow().is_visible() {
                continue;
            }
            stack.push(child.clone());
            out.push(child);
        }
    }
    out
}

/// [`template_extra_children`] without collecting them: `f` on each
/// visible themed child at any depth (parents first), allocating nothing.
pub fn for_each_extra_child(comp: &ComponentRef, f: &mut dyn FnMut(&ComponentRef)) {
    let c = comp.borrow();
    let Some(ext) = as_themed_ref(&*c).and_then(|t| t.theme_ext()) else {
        return;
    };
    for child in &ext.children {
        if !child.borrow().is_visible() {
            continue;
        }
        f(child);
        for_each_extra_child(child, f);
    }
}

/// Runs `f` on the component's [`Themed`] side.
fn with_themed<R>(comp: &ComponentRef, f: impl FnOnce(&mut dyn Themed) -> R) -> Option<R> {
    let mut c = comp.borrow_mut();
    as_themed(&mut *c).map(f)
}

/// Selects and starts `name` on the component, then applies its first
/// frame (`selectStoryboard(name)` + `startStoryboard()` + `update(0)`).
fn start_with_first_frame(comp: &ComponentRef, name: &str) -> bool {
    let started = with_themed(comp, |t| {
        let found = select_storyboard(t, name);
        if found {
            start_storyboard(t);
        }
        found
    })
    .unwrap_or(false);
    if started {
        comp.borrow_mut().update(0);
    }
    started
}

/// `GridTileComponent::handleStoryBoard(activate)` of a grid tile drawn
/// by an item template instance: `activate` (or `deactivate`), else the
/// default storyboard, on the instance and on every visible themed child
/// at any depth (carbon's `Icons` selection frame, a nine-patch two
/// containers down); a child without either replays its `scroll`
/// storyboard when deactivated.
pub fn handle_template_storyboard(comp: &ComponentRef, activate: bool) {
    let event = if activate { "activate" } else { "deactivate" };
    with_themed(comp, |t| {
        if is_storyboard_running(t, "activate") || is_storyboard_running(t, "deactivate") {
            deselect_storyboard(t, false);
        }
        if select_storyboard(t, event) || select_storyboard(t, "") {
            start_storyboard(t);
        }
    });

    for child in template_extra_children(comp) {
        with_themed(&child, |t| {
            if is_storyboard_running(t, "activate") || is_storyboard_running(t, "deactivate") {
                deselect_storyboard(t, false);
            }
        });
        if start_with_first_frame(&child, event) {
            continue;
        }
        let default = with_themed(&child, |t| {
            select_storyboard(t, "").then(|| is_storyboard_running(t, ""))
        })
        .flatten();
        match default {
            Some(false) => {
                with_themed(&child, start_storyboard);
                child.borrow_mut().update(0);
            }
            Some(true) => {}
            None if !activate => {
                with_themed(&child, |t| {
                    if is_storyboard_running(t, "scroll") {
                        deselect_storyboard(t, false);
                    }
                });
                start_with_first_frame(&child, "scroll");
            }
            None => {}
        }
    }
}

/// `GridTileComponent::setSelected` of a tile staying unselected: the
/// instance's and its themed children's `scroll` storyboards replay.
pub fn play_template_scroll(comp: &ComponentRef) {
    with_themed(comp, |t| {
        if select_storyboard(t, "scroll") {
            start_storyboard(t);
        }
    });
    for child in template_extra_children(comp) {
        with_themed(&child, |t| {
            if is_storyboard_running(t, "scroll") {
                deselect_storyboard(t, false);
            }
            if select_storyboard(t, "scroll") {
                start_storyboard(t);
            }
        });
    }
}

/// `GridTileComponent::update`'s storyboard part: a finished storyboard
/// of the instance or of a themed child is deselected, its last values
/// kept (`deselectStoryboard(false)`).
/// Called every frame: walks the children in place (no allocation).
pub fn release_finished_template_storyboards(comp: &ComponentRef) {
    fn release(c: &ComponentRef) {
        with_themed(c, |t| {
            let finished = t
                .theme_ext()
                .and_then(|e| e.animator.as_ref())
                .is_some_and(|a| !a.is_running());
            if finished {
                deselect_storyboard(t, false);
            }
        });
    }
    fn visit(c: &ComponentRef) {
        let parent = c.borrow();
        let Some(ext) = as_themed_ref(&*parent).and_then(|t| t.theme_ext()) else {
            return;
        };
        for child in &ext.children {
            if !child.borrow().is_visible() {
                continue;
            }
            release(child);
            visit(child);
        }
    }
    release(comp);
    visit(comp);
}

/// `GridTileComponent::onShow` of a tile drawn by an item template
/// instance: the instance is shown, then a selected tile plays
/// `activate`, the others their default (or `scroll`) storyboard.
pub fn show_template(comp: &ComponentRef, selected: bool) {
    comp.borrow_mut().on_show();
    if selected {
        handle_template_storyboard(comp, true);
        return;
    }
    with_themed(comp, |t| {
        if select_storyboard(t, "") {
            start_storyboard(t);
        }
    });
    for child in template_extra_children(comp) {
        with_themed(&child, |t| {
            if select_storyboard(t, "") || select_storyboard(t, "scroll") {
                start_storyboard(t);
            }
        });
    }
}

/// `GridTileComponent::onHide` of a tile drawn by an item template
/// instance: a selected tile's running storyboards stop, their first
/// values restored.
pub fn hide_template(comp: &ComponentRef, selected: bool) {
    comp.borrow_mut().on_hide();
    if !selected {
        return;
    }
    let stop = |c: &ComponentRef| {
        with_themed(c, |t| {
            if is_storyboard_running(t, "") {
                deselect_storyboard(t, true);
            }
        });
    };
    stop(comp);
    for child in template_extra_children(comp) {
        stop(&child);
    }
}

/// Whether a themed child of an item template instance has a binding
/// whose expression contains `needle` (`{game:favorite}`).
pub fn template_binds(comp: &ComponentRef, needle: &str) -> bool {
    template_children(comp).iter().any(|child| {
        let bound = {
            let c = child.borrow();
            as_themed_ref(&*c)
                .and_then(|t| t.theme_ext())
                .is_some_and(|e| e.bindings.iter().any(|(_, b)| b.source().contains(needle)))
        };
        bound || template_binds(child, needle)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core::gui_component::GuiComponentBase;

    /// A minimal themed component for the animator and binding tests.
    pub struct Probe {
        pub base: GuiComponentBase,
        pub ext: Option<Box<ThemeExt>>,
        pub opacity: f32,
        pub text: String,
    }

    impl Default for Probe {
        fn default() -> Self {
            Self {
                base: GuiComponentBase::new(),
                ext: None,
                opacity: 1.0,
                text: String::new(),
            }
        }
    }

    impl GuiComponent for Probe {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
    }

    impl Themed for Probe {
        fn theme_ext(&self) -> Option<&ThemeExt> {
            self.ext.as_deref()
        }
        fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
            &mut self.ext
        }
        fn theme_type(&self) -> &'static str {
            "text"
        }
        fn get_property(&self, name: &str) -> Option<PropValue> {
            match name {
                "opacity" => Some(PropValue::Float(self.opacity)),
                "text" => Some(PropValue::Str(self.text.clone())),
                _ => get_shared_property(self, name),
            }
        }
        fn set_property(&mut self, name: &str, value: &PropValue) {
            match (name, value) {
                ("opacity", PropValue::Float(f)) => self.opacity = *f,
                ("text", PropValue::Str(s)) => self.text = s.clone(),
                _ => set_shared_property(self, name, value),
            }
        }
        fn apply_element(&mut self, _: &Rc<ThemeData>, _: &ThemeElement, _: u32, _: Vec2) {}
    }

    #[test]
    fn pre_transform_folds_offset_and_scale_origin() {
        let mut ext = ThemeExt::new("text");
        let t = ext.pre_transform(&Transform::IDENTITY, Vec2::new(100.0, 50.0), 1.0);
        assert_eq!(t.translation(), Vec3::ZERO);
        ext.screen_offset = Vec2::new(10.0, 5.0);
        // scale 2 around the center: the top-left moves by -size/2
        let t = ext.pre_transform(&Transform::IDENTITY, Vec2::new(100.0, 50.0), 2.0);
        assert_eq!(t.translation(), Vec3::new(10.0 - 50.0, 5.0 - 25.0, 0.0));
        // images scale around their top-left corner
        let ext = ThemeExt::new("image");
        let t = ext.pre_transform(&Transform::IDENTITY, Vec2::new(100.0, 50.0), 2.0);
        assert_eq!(t.translation(), Vec3::ZERO);
    }

    #[test]
    fn shared_properties_round_trip_in_the_client_rect() {
        crate::core::components::test_util::screen();
        let mut p = Probe::default();
        p.ext_mut().client = Vec4::new(100.0, 50.0, 200.0, 100.0);
        p.set_property("pos", &PropValue::Pair(Vec2::new(0.5, 0.5)));
        assert_eq!(p.get_position(), Vec3::new(200.0, 100.0, 0.0));
        assert_eq!(p.get_property("x"), Some(PropValue::Float(0.5)));
        p.set_property("w", &PropValue::Float(0.25));
        assert_eq!(p.get_size().x, 50.0);
        p.set_property("offset", &PropValue::Pair(Vec2::new(0.5, 0.0)));
        assert_eq!(p.theme_ext().unwrap().screen_offset, Vec2::new(640.0, 0.0));
        p.set_property("visible", &PropValue::Bool(false));
        assert!(!p.is_visible());
        assert_eq!(p.get_property("nope"), None);
    }

    struct Game;

    impl BindingSource for Game {
        fn get(&self, ns: &str, path: &str) -> Option<BoundValue> {
            match (ns, path) {
                ("game", "name") => Some(BoundValue::Str("Sonic".to_owned())),
                ("game", "favorite") => Some(BoundValue::Bool(true)),
                _ => None,
            }
        }
    }

    use crate::core::components::image_component::ImageComponent;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::components::text_component::TextComponent;
    use crate::core::renderer::{Pixels, TextureType};

    fn png(dir: &std::path::Path, name: &str, rgba: [u8; 4]) -> String {
        let p = dir.join(name);
        image::RgbaImage::from_pixel(8, 8, image::Rgba(rgba))
            .save(&p)
            .unwrap();
        p.to_str().unwrap().to_owned()
    }

    #[test]
    fn retropie_themes_create_no_batocera_state() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme(
            r#"<view name="detailed">
                 <image name="logo" extra="true"><pos>0 0</pos><size>0.1 0.1</size></image>
                 <text name="t" extra="true"><text>x</text></text>
               </view>"#,
        );
        for c in ThemeData::make_extras(&theme, "detailed") {
            let c = c.borrow();
            let t = as_themed_ref(&*c).expect("registered");
            assert!(t.theme_ext().is_none(), "{}", t.theme_type());
            if let Some(img) = c.as_any().downcast_ref::<ImageComponent>() {
                assert!(!img.has_batocera_properties());
            }
        }
    }

    #[test]
    fn bindings_update_bound_extras_only() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <text name="title" extra="true"><text>{game:name}</text><pos>0 0</pos></text>
                 <text name="fixed" extra="true"><text>static</text></text>
                 <rectangle name="fav"><visible>{game:favorite}</visible></rectangle>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        assert_eq!(extras.len(), 3);
        let bound = BoundComponents::collect(&extras);
        assert_eq!(bound.len(), 2);
        bound.update(&Game);
        let title = extras[0].borrow();
        let title = title.as_any().downcast_ref::<TextComponent>().unwrap();
        assert_eq!(title.text(), "Sonic");
        assert!(extras[2].borrow().is_visible());
    }

    #[test]
    fn storyboards_start_on_show_and_tick_only_while_running() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <text name="t" extra="true"><text>x</text><color>FFFFFFFF</color>
                   <storyboard>
                     <animation property="opacity" from="0" to="1" duration="100"/>
                   </storyboard>
                 </text>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        let c = &extras[0];
        assert!(!is_storyboard_running(
            as_themed(&mut *c.borrow_mut()).unwrap(),
            ""
        ));
        c.borrow_mut().on_show();
        c.borrow_mut().update(16);
        assert_eq!(c.borrow().get_opacity(), 40, "16 ms of 100");
        c.borrow_mut().update(100);
        assert_eq!(c.borrow().get_opacity(), 255);
        assert!(!is_storyboard_running(
            as_themed(&mut *c.borrow_mut()).unwrap(),
            ""
        ));
    }

    #[test]
    fn image_effects_are_drawn_from_a_baked_texture() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let rec = Recorder::install(1280, 720);
        let dir = tempfile::tempdir().unwrap();
        let red = png(dir.path(), "red.png", [255, 0, 0, 255]);
        let theme = test_util::theme_batocera(&format!(
            r#"<view name="detailed">
                 <image name="a" extra="true"><path>{red}</path><size>0.1 0.1</size>
                   <saturation>0</saturation><reflexion>0.5 0</reflexion></image>
                 <image name="b" extra="true"><path>{red}</path><size>0.1 0.1</size></image>
               </view>"#
        ));
        let extras = ThemeData::make_extras(&theme, "detailed");
        for c in &extras {
            c.borrow_mut().render(&Transform::IDENTITY);
        }
        let cmds = rec.frame();
        // a: the baked quad and its mirror; b: the plain texture
        assert_eq!(cmds.len(), 3);
        let first =
            |cmd: &crate::core::renderer::DrawCmd| match &*cmd.texture.as_ref().unwrap().pixels() {
                Pixels::Rgba(p) => p[0],
                Pixels::Alpha(_) => unreachable!(),
            };
        let gray = first(&cmds[0]);
        assert_eq!((gray >> 16) & 0xFF, (gray >> 8) & 0xFF, "desaturated");
        assert!(std::rc::Rc::ptr_eq(
            cmds[0].texture.as_ref().unwrap(),
            cmds[1].texture.as_ref().unwrap()
        ));
        assert_eq!(first(&cmds[2]) & 0xFFFFFF, 0xFF0000);
        // the mirror sits below the image, fading out
        assert!(cmds[1].bounds.y > cmds[0].bounds.y);
    }

    #[test]
    fn text_glow_is_one_baked_layer() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        crate::core::components::register_theme_extras();
        let rec = Recorder::install(1280, 720);
        let theme = test_util::theme_batocera(
            r#"<view name="detailed">
                 <text name="t" extra="true"><text>Glow</text><glowColor>FF0000FF</glowColor>
                   <glowSize>2</glowSize></text>
               </view>"#,
        );
        let extras = ThemeData::make_extras(&theme, "detailed");
        extras[0].borrow_mut().render(&Transform::IDENTITY);
        let cmds = rec.frame();
        let glow = &cmds[0];
        let tex = glow.texture.as_ref().unwrap();
        assert_eq!(tex.kind(), TextureType::Alpha);
        assert_eq!(glow.verts[0].col, 0xFF0000FF);
        // the text itself follows, drawn once
        assert!(cmds.len() >= 2);
        // the second frame reuses the layer
        extras[0].borrow_mut().render(&Transform::IDENTITY);
        let again = rec.frame();
        assert!(std::rc::Rc::ptr_eq(tex, again[0].texture.as_ref().unwrap()));
    }

    #[test]
    fn globals_wrap_the_item() {
        crate::core::components::test_util::screen();
        let src = WithGlobals(&Game);
        assert_eq!(
            src.get("game", "name"),
            Some(BoundValue::Str("Sonic".to_owned()))
        );
        assert_eq!(
            src.get("global", "screenWidth"),
            Some(BoundValue::Int(1280))
        );
        assert_eq!(src.get("global", "vertical"), Some(BoundValue::Bool(false)));
        assert_eq!(src.get("global", "nope"), None);
    }
}
