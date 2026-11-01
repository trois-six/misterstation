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
use crate::app::guis::gui_gamelist_options::GuiGamelistOptions;
use crate::app::views::ui_mode_controller;
use crate::app::views::view_controller;
use crate::core::animations::{Animation, AnimationController, FinishedCallback};
use crate::core::backend::keycodes::SDLK_r;
use crate::core::backend::keymod;
use crate::core::gui_component::{self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase};
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig};
use crate::core::math::{self, Transform, Vec2i};
use crate::core::renderer;
use crate::core::sound::Sound;
use crate::core::theme_data::ThemeData;
use crate::core::{input_manager, settings, window};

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
    fn get_name(&self) -> &'static str;
    fn launch(&mut self, game: &FileDataRef);
}

/// `std::shared_ptr<IGameListView>`. Code reachable from a view's own input
/// handler must not borrow that view again: go through `window::defer`.
pub type IGameListViewRef = Rc<RefCell<dyn IGameListView>>;

/// `IGameListView::input`, up to (excluding) its final
/// `GuiComponent::input(config, input)`: returns true if the input was
/// consumed; the caller then runs the children (see [`input_children`]).
///
/// ES pushes `GuiGamelistOptions` here; its constructor reads this view
/// through the controller, so it is created right after this input.
pub fn input<V: IGameListView + ?Sized>(
    view: &mut V,
    root: &FileDataRef,
    config: &InputConfig,
    input: Input,
) -> bool {
    // select to open GuiGamelistOptions
    if !ui_mode_controller::is_ui_mode_kid()
        && config.is_mapped_to("select", input)
        && input.value != 0
    {
        Sound::get_from_theme(&view.get_theme(), view.get_name(), "menuOpen").play();
        let system = root.get_system();
        window::defer(move || {
            window::push_gui(gui_component::make(GuiGamelistOptions::new(&system)));
        });
        return true;

        // Ctrl-R to reload a view when debugging
    } else if settings::get_bool("Debug")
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

/// `GuiComponent::input`: the children in order, until one consumes the
/// input (what a component overriding `input` chains to).
pub fn input_children(base: &GuiComponentBase, config: &InputConfig, input: Input) -> bool {
    for c in &base.children {
        if c.borrow_mut().input(config, input) {
            return true;
        }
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
    use crate::core::gui_component::BasicComponent;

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

    #[test]
    fn component_animations_advance_through_their_child() {
        let a: ComponentRef = gui_component::make(BasicComponent::default());
        let container: ComponentRef = gui_component::make(BasicComponent::default());
        let (a_id, c_id) = (a.borrow().id(), container.borrow().id());
        let mut anims = ComponentAnimations::new();
        let i = anims.register(a.clone(), c_id);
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
