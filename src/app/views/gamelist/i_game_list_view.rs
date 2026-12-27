//! Port of `es-app/src/views/gamelist/IGameListView.{h,cpp}`.
//!
//! `IGameListView` is the interface the controller, the collections and the
//! menus use ([`IGameListView`], [`IGameListViewRef`]). Its non-virtual code
//! (`input`, `getHelpStyle`, `render`) is ported as free functions the views
//! call from their trait implementations.
//!
//! # Calling the controller from a view
//!
//! A view's input is dispatched by the `ViewController`, so the view is
//! mutably borrowed while ES's code calls `ViewController::get()->...`
//! from it, and most of those calls reach the view again (`onHide`,
//! `getCursor`). The views queue such calls with `window::defer`: they run
//! right after the current input, which is when ES's call would have
//! returned anyway (nothing else happens in between). A view reloading
//! itself (`reloadGameListView(this)`) goes through
//! `ViewController::request_reload_game_list_view`.
//!
//! # Animations of the info panels
//!
//! ES fades the metadata components of the detailed, video and grid views
//! with an animation in each component's slot 0 whose function calls
//! `comp->setOpacity()`. That function runs inside the component's own
//! `update`, where the component is mutably borrowed in Rust. Those
//! animations are kept in a [`ComponentAnimations`] owned by the view, which
//! advances each one right before the view updates the child it belongs to
//! (ES's `updateSelf` runs first in `GuiComponent::update`), so the
//! component's opacity changes at the same point of the frame.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::file_data::{FileChangeType, FileDataRef};
use crate::app::views::view_controller;
use crate::core::animations::{Animation, AnimationController, FinishedCallback};
use crate::core::backend::keycodes::SDLK_r;
use crate::core::backend::keymod;
use crate::core::gui_component::{ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::math::{self, Transform, Vec2i};
use crate::core::renderer;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::ThemeData;
use crate::core::{input_manager, settings};

/// `class IGameListView : public GuiComponent`: the pure virtual interface
/// plus `setTheme` / `getTheme`.
pub trait IGameListView: GuiComponent {
    fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType);
    fn on_theme_changed(&mut self, theme: &Rc<ThemeData>);
    /// `setTheme`.
    fn set_theme(&mut self, theme: &Rc<ThemeData>);
    /// `getTheme`.
    fn get_theme(&self) -> Rc<ThemeData>;
    fn get_cursor(&mut self) -> FileDataRef;
    /// `setCursor(file, refreshListCursorPos = false)`.
    fn set_cursor(&mut self, file: &FileDataRef, refresh_list_cursor_pos: bool);
    fn get_viewport_top(&mut self) -> i32;
    fn set_viewport_top(&mut self, index: i32);
    /// `remove(game, deleteFile, refreshView = true)`.
    fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool);
    /// Batocera's `onDefaultVersionChanged`: the version `version` stands
    /// for its game now; the list is made again.
    fn on_default_version_changed(&mut self, _version: &FileDataRef) {}
    /// The theme view the view is drawn with: its type (`basic`...), or
    /// the custom view of the theme it was made for.
    fn get_name(&self) -> &'static str;
    fn launch(&mut self, game: &FileDataRef);
    /// Batocera's `setThemeName(name)`: draws the view with the theme's custom
    /// view `name` (made from this view's type), before
    /// [`set_theme`](Self::set_theme). Views without theme have nothing to do.
    fn set_theme_name(&mut self, _name: &str) {}
    /// Not in ES (Degauss's folder rotation): the folder open in the list,
    /// `None` at the system's top.
    fn open_folder(&self) -> Option<FileDataRef> {
        None
    }
    /// Not in ES (`artwork_prefetch`): the selected entry's index and the
    /// number of entries; `None` for a view without artwork.
    fn cursor_place(&self) -> Option<(usize, usize)> {
        None
    }
    /// Not in ES (`artwork_prefetch`): the textures the info panel would
    /// show for entry `index`, those not in memory not read yet.
    fn prefetch_artwork(&self, _index: usize) -> Vec<Rc<TextureResource>> {
        Vec::new()
    }
}

thread_local! {
    /// The custom view names given to views, kept for the run: a theme
    /// declares a few, and views are rebuilt with the same names.
    static THEME_NAMES: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// `name` as a `&'static str` for [`IGameListView::get_name`]: the theme
/// view names are interned (leaked once per distinct name, a few bytes).
pub fn intern_theme_name(name: &str) -> &'static str {
    THEME_NAMES.with(|names| {
        let mut names = names.borrow_mut();
        if let Some(found) = names.iter().find(|n| **n == name) {
            return *found;
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        names.push(leaked);
        leaked
    })
}

/// `std::shared_ptr<IGameListView>`. Code reachable from a view's own input
/// handler must not borrow that view again: go through `window::defer`.
pub type IGameListViewRef = Rc<RefCell<dyn IGameListView>>;

/// `IGameListView::input`, up to (excluding) its final
/// `GuiComponent::input(config, input)`: returns true if the input was
/// consumed; the caller then runs the children (see `GuiComponentBase::input_children`).
///
/// ES opens `GuiGamelistOptions` on `select` here; with Batocera's
/// buttons, `select` is the game list's own (`ISimpleGameListView`: a
/// short press opens the options, a long press shows the favorites only),
/// so it never reaches this function.
pub fn input<V: IGameListView + ?Sized>(
    view: &mut V,
    _root: &FileDataRef,
    config: &InputConfig,
    input: Input,
) -> bool {
    // Ctrl-R to reload a view when debugging
    if settings::get_bool("Debug")
        && config.get_device_id() == DEVICE_KEYBOARD
        && (input_manager::get_mod_state() & (keymod::LCTRL | keymod::RCTRL)) != 0
        && input.id == SDLK_r
        && input.value != 0
    {
        log::debug!("reloading view");
        view_controller::get().request_reload_game_list_view(view.id(), true);
        return true;
    }

    false
}

/// `IGameListView::getHelpStyle`.
pub fn get_help_style(theme: &Rc<ThemeData>, name: &str) -> HelpStyle {
    let mut style = HelpStyle::new();
    style.apply_theme(theme, name);
    style
}

/// `IGameListView::render`: the children, clipped to the view.
pub fn render<V: GuiComponent + ?Sized>(view: &mut V, parent_trans: &Transform) {
    let trans = *parent_trans * view.get_transform();

    let scale_x = trans.m[0];
    let scale_y = trans.m[5];

    let pos = Vec2i::new(
        math::round(trans.translation().x) as i32,
        math::round(trans.translation().y) as i32,
    );
    let size = view.base().size();
    let size = Vec2i::new(
        math::round(size.x * scale_x) as i32,
        math::round(size.y * scale_y) as i32,
    );

    renderer::push_clip_rect(pos, size);
    view.base().render_children(&trans);
    renderer::pop_clip_rect();
}

/// `GuiComponent::addChild`: ES appends the component, then removes it
/// from its previous parent, so adding a child again moves it to the end.
pub fn add_child(base: &mut GuiComponentBase, cmp: ComponentRef) {
    base.remove_child(&cmp);
    base.add_child(cmp);
}

/// One animated component of a [`ComponentAnimations`].
struct ComponentAnimation {
    comp: ComponentRef,
    /// The child of the view through which `comp` is updated (itself, or
    /// its container).
    via: ComponentId,
    controller: Option<AnimationController>,
}

/// Slot 0 of components a view animates (see the module documentation).
#[derive(Default)]
pub struct ComponentAnimations {
    entries: Vec<ComponentAnimation>,
    playing: usize,
}

impl ComponentAnimations {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `comp`, updated by the view through its child `via`; returns
    /// its index.
    pub fn register(&mut self, comp: ComponentRef, via: ComponentId) -> usize {
        self.entries.push(ComponentAnimation {
            comp,
            via,
            controller: None,
        });
        self.entries.len() - 1
    }

    /// The component at `i`.
    pub fn component(&self, i: usize) -> &ComponentRef {
        &self.entries[i].comp
    }

    /// The number of components.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No component registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `comp->isAnimationPlaying(0)`.
    pub fn is_animation_playing(&self, i: usize) -> bool {
        self.entries[i].controller.is_some()
    }

    /// `comp->isAnimationReversed(0)`.
    pub fn is_animation_reversed(&self, i: usize) -> bool {
        self.entries[i]
            .controller
            .as_ref()
            .expect("no animation in slot")
            .is_reversed()
    }

    /// `comp->setAnimation(anim, delay, finishedCallback, reverse)`.
    pub fn set_animation(
        &mut self,
        i: usize,
        animation: Box<dyn Animation>,
        delay: i32,
        finished_callback: Option<FinishedCallback>,
        reverse: bool,
    ) {
        let old = self.entries[i].controller.replace(AnimationController::new(
            animation,
            delay,
            finished_callback,
            reverse,
        ));
        if old.is_none() {
            self.playing += 1;
        }
        drop(old);
    }

    /// `advanceAnimation(0, deltaTime)` of the components the view updates
    /// through its child `via` (their `updateSelf`).
    pub fn advance_for(&mut self, via: ComponentId, delta_time: i32) {
        if self.playing == 0 {
            return;
        }
        for e in &mut self.entries {
            if e.via != via {
                continue;
            }
            let Some(c) = e.controller.as_mut() else {
                continue;
            };
            if c.update(delta_time) {
                let done = e.controller.take();
                self.playing -= 1;
                drop(done);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::core::animations::LambdaAnimation;
    use crate::core::gui_component::{self, BasicComponent};

    #[test]
    fn add_child_moves_an_existing_child_to_the_end() {
        let mut base = GuiComponentBase::new();
        let a: ComponentRef = gui_component::make(BasicComponent::default());
        let b: ComponentRef = gui_component::make(BasicComponent::default());
        add_child(&mut base, a.clone());
        add_child(&mut base, b.clone());
        add_child(&mut base, a.clone());
        assert_eq!(base.children.len(), 2);
        assert!(Rc::ptr_eq(&base.children[0], &b));
        assert!(Rc::ptr_eq(&base.children[1], &a));
    }

    /// A theme's view names are interned once each: a view rebuilt with
    /// the same name gets the same string.
    #[test]
    fn theme_view_names_are_interned_once() {
        let first = intern_theme_name("Boxes");
        let other = intern_theme_name("Wheel");
        let again = intern_theme_name(&String::from("Boxes"));
        assert_eq!((first, other), ("Boxes", "Wheel"));
        assert!(std::ptr::eq(first, again));
        assert!(!std::ptr::eq(first, other));
    }

    #[test]
    fn component_animations_advance_through_their_child() {
        let a: ComponentRef = gui_component::make(BasicComponent::default());
        let container: ComponentRef = gui_component::make(BasicComponent::default());
        let (a_id, c_id) = (a.borrow().id(), container.borrow().id());
        let mut anims = ComponentAnimations::new();
        assert!(anims.is_empty());
        let i = anims.register(a.clone(), c_id);
        assert!(!anims.is_empty());
        assert_eq!(anims.len(), 1);
        assert!(!anims.is_animation_playing(i));

        let value = Rc::new(Cell::new(-1.0f32));
        let v = value.clone();
        anims.set_animation(
            i,
            Box::new(LambdaAnimation::new(move |t| v.set(t), 100)),
            0,
            None,
            true,
        );
        assert!(anims.is_animation_playing(i));
        assert!(anims.is_animation_reversed(i));

        // not through this child
        anims.advance_for(a_id, 50);
        assert_eq!(value.get(), -1.0);
        anims.advance_for(c_id, 50);
        assert_eq!(value.get(), 0.5);
        anims.advance_for(c_id, 50);
        assert_eq!(value.get(), 0.0);
        assert!(!anims.is_animation_playing(i));
    }
}
