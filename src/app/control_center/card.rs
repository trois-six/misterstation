//! The control center's card (the behavior of Batocera's
//! `GuiControlCenter`): tabs of controls sliding down from the top of the
//! screen, used with a pad, a keyboard, a mouse or a finger.
//!
//! The same card shows in the frontend ([`Host::Frontend`]) and in the
//! second program shown over a game ([`Host::Window`], `super::process`).
//!
//! It asks for a frame only when something moves or a value changed;
//! between two readings of the values nothing runs (Batocera draws and
//! wakes at every frame while it shows).

mod layout;
pub mod look;
mod render;
mod sheet;
pub mod texts;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::Duration;

use self::layout::Layout;
use self::look::Look;
use self::sheet::Sheet;
use self::texts::Texts;
use super::history;
use super::model::{
    Action, BindingId, Button, Changed, ItemId, Kind, Model, PLAYER_BUTTONS, Press, is_on,
};
use super::shell::{self, Reply, Shell, has_commands};
use super::spectrum::{BANDS, Spectrum};
use super::text_viewer::GuiTextViewer;
use crate::app::guis::gui_image_viewer;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::video_component::get_ticks;
use crate::core::components::web_image_component::WebImageComponent;
use crate::core::frame_elision;
use crate::core::gui_component::{self, ComponentId, GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{DEVICE_MOUSE, Input, InputConfig, button_back, button_ok};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2};
use crate::core::mouse::{self, HitTest};
use crate::core::power_saver;
use crate::core::renderer::{self, Rect, Vertex};
use crate::core::resources::font::Font;
use crate::core::window;

const SLIDE_IN_MS: f32 = 320.0;
const SLIDE_OUT_MS: f32 = 260.0;
/// The longest step of the slide: the first frame of a card that was
/// hidden carries the whole wait.
const MAX_STEP_MS: i32 = 33;
/// A choice made with left and right is applied after this.
const CYCLER_APPLY_MS: i32 = 900;
const REPEAT_DELAY_MS: i32 = 380;
const REPEAT_MS: i32 = 110;
const BARS_FADE_MS: f32 = 250.0;
const BARS_RISE_MS: f32 = 40.0;
const BARS_FALL_MS: f32 = 120.0;
/// How often the graphs off the screen are read.
pub const HIDDEN_SAMPLE_MS: i32 = 30_000;
const HISTORY_SAVE_MS: i32 = 1000;
/// Pictures from an address are kept this long on disk.
const PICTURE_CACHE_S: f64 = 30.0;
/// The most a document's download takes.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// Quits the game as its hotkey does: the card holds the pads.
const QUIT_GAME: &str = "batocera-es-swissknife --emupid >/dev/null && hotkeygen --send exit";

/// Where the card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// On the frontend's window, removed when it closes.
    Frontend,
    /// Alone in a window, hidden and shown again.
    Window,
}

/// Which answer of the shell is which.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tag {
    Binding(BindingId),
    /// An action of an element ended; what follows it.
    Action(ItemId, String, Vec<String>),
    Document(ItemId),
    /// The names, the arguments and the choices of the list opened with
    /// this number.
    SheetNames(u32),
    SheetArguments(u32),
    SheetChoice(u32, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    None,
    Tabs,
    Header(usize),
    Item(ItemId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    None,
    /// Pressed, not moved yet.
    Pending,
    Scroll,
    Slider(ItemId),
    /// The card follows the finger up.
    Dismiss,
}

/// The finger or the mouse button held.
#[derive(Debug, Clone, Copy)]
struct Pointer {
    drag: Drag,
    down: Vec2,
    down_scroll: f32,
    down_item: Option<ItemId>,
    last_y: i32,
    last_ticks: i32,
    /// Pixels per millisecond.
    velocity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Slide {
    /// 0 hidden, 1 in place.
    In(f32),
    /// From 1 to 0; where it started, and whether a finger threw it.
    Out {
        shown: f32,
        from: f32,
        flung: bool,
    },
    Closed,
}

/// See the [module](self).
#[allow(clippy::struct_excessive_bools)] // (independent states)
pub struct GuiControlCenter {
    base: GuiComponentBase,
    host: Host,
    /// The card is as high as its content (else the window's size).
    fit_content: bool,
    /// The height of the output the card is on.
    output_height: f32,
    /// The part of the screen the game shows in; empty: all of it.
    area: Rect,

    model: Model,
    shell: Shell<Tag>,
    spectrum: Spectrum,
    look: Look,
    texts: Texts,
    help_font: Rc<Font>,
    pictures: HashMap<ItemId, WebImageComponent>,
    logos: HashMap<ItemId, ImageComponent>,
    /// The corners being drawn (kept: no allocation per frame).
    strip: Vec<Vertex>,
    scratch: String,

    layout: Layout,
    layout_dirty: bool,
    dirty: bool,

    slide: Slide,
    /// The card is up by this much, a finger holding it or springing back.
    drag_offset: f32,
    pointer: Pointer,
    tab: usize,
    tab_chosen: bool,
    focus: Focus,
    /// Off after a touch, until a button is pressed.
    show_focus: bool,
    scroll: f32,
    /// A slider's button held: its direction and the time to the next
    /// step.
    repeat: Option<(i32, i32)>,
    hotkey_down: bool,
    sheet: Option<Sheet>,
    sheets_opened: u32,

    /// The dialogs and documents it opened.
    above: Vec<ComponentId>,

    /// Run once the card is gone, so that their keys reach the game.
    close_actions: Vec<String>,
    #[cfg(feature = "sdl")]
    rescreen: bool,

    history: Option<history::File>,
    history_dirty: bool,
    history_ms: i32,
    history_save_ms: i32,

    /// The main loop is kept running (`power_saver::hold`).
    held: bool,
}

impl Drop for GuiControlCenter {
    fn drop(&mut self) {
        self.hold(false);
    }
}

/// What a card is made for.
#[derive(Debug, Clone)]
pub struct Setup<'a> {
    pub host: Host,
    /// The file describing it.
    pub xml: &'a str,
    pub fit_content: bool,
    pub output_height: f32,
    /// The frontend's web API.
    pub api: SocketAddr,
    /// The graphs' history, kept from one card to the next.
    pub history: Option<history::File>,
}

impl GuiControlCenter {
    /// The card, closed: [`open`](Self::open) shows it.
    #[must_use]
    pub fn new(setup: &Setup<'_>) -> Self {
        let catalog = super::catalog::Catalog::load();
        let translate = |text: &str| catalog.translate(text);
        let mut model = match Model::load(setup.xml, &translate, setup.output_height) {
            Ok(model) => model,
            Err(e) => {
                log::error!("ControlCenter: unable to parse {}: {e}", setup.xml);
                Model::default()
            }
        };
        if let Some(file) = &setup.history {
            file.load(&mut model);
        }
        let look = Look::new(setup.output_height);
        let help_font = Self::help_font(&look, &HelpStyle::new());
        let mut card = Self {
            base: GuiComponentBase::new(),
            host: setup.host,
            fit_content: setup.fit_content,
            output_height: setup.output_height,
            area: Rect::default(),
            model,
            shell: Shell::new(setup.api),
            spectrum: Spectrum::default(),
            look,
            texts: Texts::default(),
            help_font,
            pictures: HashMap::new(),
            logos: HashMap::new(),
            strip: Vec::new(),
            scratch: String::new(),
            layout: Layout::default(),
            layout_dirty: true,
            dirty: true,
            slide: Slide::Closed,
            drag_offset: 0.0,
            pointer: Pointer {
                drag: Drag::None,
                down: Vec2::ZERO,
                down_scroll: 0.0,
                down_item: None,
                last_y: 0,
                last_ticks: 0,
                velocity: 0.0,
            },
            tab: 0,
            tab_chosen: false,
            focus: Focus::None,
            show_focus: true,
            scroll: 0.0,
            repeat: None,
            hotkey_down: false,
            sheet: None,
            sheets_opened: 0,
            above: Vec::new(),
            close_actions: Vec::new(),
            #[cfg(feature = "sdl")]
            rescreen: false,
            history: setup.history.clone(),
            history_dirty: false,
            history_ms: 0,
            history_save_ms: 0,
            held: false,
        };
        #[allow(clippy::cast_precision_loss)]
        card.set_size(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        for id in card.model.items.keys().copied().collect::<Vec<_>>() {
            card.load_picture(id);
        }
        card.load_logos();
        card
    }

    /// The help follows the size of the card's text.
    fn help_font(look: &Look, style: &HelpStyle) -> Rc<Font> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let size = (look.fonts.text.get_size() as f32 * 0.9) as i32;
        let path = style.font.as_ref().map(|f| f.get_path());
        Font::get(size, path.unwrap_or(look.fonts.text.get_path()))
    }

    /// The part of the screen the game shows in, between the bezels.
    #[cfg(feature = "sdl")]
    pub fn set_area(&mut self, area: Rect) {
        if area != self.area {
            self.area = area;
            self.layout_dirty = true;
        }
    }

    /// Slides the card in, on its first tab, its values read again.
    pub fn open(&mut self) {
        self.slide = Slide::In(0.0);
        self.hotkey_down = false;
        self.drag_offset = 0.0;
        self.pointer.drag = Drag::None;
        self.scroll = 0.0;
        self.focus = Focus::None;
        self.tab_chosen = false;
        self.sheet = None;
        self.repeat = None;
        self.show_focus = true;
        self.layout_dirty = true;
        self.dirty = true;
        self.refresh_all();
        self.update_help_prompts();
        self.keep_running();
    }

    /// Slides the card out, and closes what it opened (Batocera bug fixed:
    /// only the top GUI is updated, so under a dialog it never closed).
    pub fn close(&mut self) {
        for id in self.above.drain(..) {
            window::defer(move || window::remove_gui(id));
        }
        self.slide_out(false);
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.slide == Slide::Closed
    }

    fn is_closing(&self) -> bool {
        matches!(self.slide, Slide::Out { .. } | Slide::Closed)
    }

    /// The commands to run now that the card is gone, joined.
    #[must_use]
    pub fn take_close_actions(&mut self) -> String {
        std::mem::take(&mut self.close_actions).join("; ")
    }

    /// Whether the screen the card shows on was changed from the card.
    #[cfg(feature = "sdl")]
    #[must_use]
    pub fn take_rescreen(&mut self) -> bool {
        std::mem::take(&mut self.rescreen)
    }

    /// Whether the card must be drawn again since the last call.
    #[cfg(feature = "sdl")]
    #[must_use]
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty) || self.is_animating()
    }

    pub fn is_animating(&self) -> bool {
        match self.slide {
            Slide::Closed => return false,
            Slide::Out { .. } => return true,
            Slide::In(shown) if shown < 1.0 => return true,
            Slide::In(_) => {}
        }
        self.drag_offset < 0.0
            || self.pointer.drag != Drag::None
            || self.repeat.is_some()
            || self.model.items.values().any(|i| match &i.kind {
                Kind::Cycler(c) => c.pending.is_some(),
                Kind::Player(p) => p.bars > 0.0,
                _ => false,
            })
    }

    // Slide -----------------------------------------------------------------

    /// How far above its place the card hides.
    #[allow(clippy::cast_precision_loss)]
    fn hidden_offset(&self) -> f32 {
        let card = self.layout.card;
        (card.y + card.h) as f32 + self.look.unit
    }

    /// 0 hidden, 1 in place.
    fn visibility(&self) -> f32 {
        match self.slide {
            Slide::Closed => 0.0,
            Slide::In(shown) => 1.0 - (1.0 - shown).powi(3),
            // a thrown card slows down, a button makes it leave faster and
            // faster
            Slide::Out { shown, from, flung } => {
                let t = 1.0 - shown;
                from * if flung {
                    (1.0 - t) * (1.0 - t)
                } else {
                    1.0 - t * t
                }
            }
        }
    }

    /// The card's place above its own.
    fn card_offset(&self) -> f32 {
        -self.hidden_offset() * (1.0 - self.visibility()) + self.drag_offset.min(0.0)
    }

    /// Notes the GUI just opened over the card, if any.
    fn note_above(&mut self) {
        if let Some(id) = window::peek_gui_id()
            && id != self.id()
        {
            self.above.push(id);
        }
    }

    fn slide_out(&mut self, flung: bool) {
        if self.is_closing() {
            return;
        }
        // from where the card is, held by a finger or not
        let from = (1.0 + self.card_offset() / self.hidden_offset()).clamp(0.0, 1.0);
        self.drag_offset = 0.0;
        self.slide = Slide::Out {
            shown: 1.0,
            from,
            flung,
        };
        self.repeat = None;
        self.sheet = None;
        self.dirty = true;
        self.update_help_prompts();
        self.keep_running();
    }

    #[allow(clippy::cast_precision_loss)]
    fn update_slide(&mut self, delta: i32) {
        let step = delta.min(MAX_STEP_MS) as f32;
        match &mut self.slide {
            Slide::In(shown) if *shown < 1.0 => {
                *shown = (*shown + step / SLIDE_IN_MS).min(1.0);
                self.dirty = true;
                if *shown >= 1.0 {
                    self.update_help_prompts();
                }
            }
            Slide::Out { shown, .. } => {
                *shown -= step / SLIDE_OUT_MS;
                self.dirty = true;
                if *shown <= 0.0 {
                    self.slide = Slide::Closed;
                    self.closed();
                    return;
                }
            }
            Slide::In(_) | Slide::Closed => {}
        }
        if self.pointer.drag == Drag::None && self.drag_offset < 0.0 && !self.is_closing() {
            // a card let go springs back
            self.drag_offset *= 0.7_f32.powf(delta as f32 / 16.0);
            self.dirty = true;
            if self.drag_offset > -1.0 {
                self.drag_offset = 0.0;
                self.update_help_prompts();
            }
        }
    }

    /// The card is out of the screen.
    fn closed(&mut self) {
        self.spectrum.stop();
        if self.host == Host::Window {
            return;
        }
        let commands = self.take_close_actions();
        if !commands.is_empty() {
            shell::spawn_detached(&commands);
        }
        window::remove_gui(self.id());
    }

    /// Keeps the main loop running while something moves, else wakes it
    /// for the next value to read.
    fn keep_running(&mut self) {
        let animating = self.is_animating();
        self.hold(animating);
        if !animating && let Some(ms) = self.next_reading_ms() {
            power_saver::wake_in(ms);
        }
    }

    fn hold(&mut self, on: bool) {
        if on == self.held {
            return;
        }
        self.held = on;
        if on {
            power_saver::hold();
        } else {
            power_saver::release();
        }
    }

    // Values ------------------------------------------------------------------

    /// Whether `tab`'s values are read: the ones of every tab, or of the
    /// one shown.
    fn is_read(&self, tab: Option<usize>) -> bool {
        tab.is_none_or(|t| t == self.tab)
    }

    /// The time to the next reading.
    #[must_use]
    pub fn next_reading_ms(&self) -> Option<i32> {
        if self.is_closed() {
            let graphs = self
                .model
                .items
                .values()
                .any(|i| matches!(i.kind, Kind::Graph(_)));
            return graphs.then(|| (HIDDEN_SAMPLE_MS - self.history_ms).max(0));
        }
        let due = self.model.bindings.iter().filter(|b| {
            self.is_read(b.tab) && !b.inflight && b.refresh_ms > 0 && has_commands(&b.template)
        });
        due.map(|b| (b.refresh_ms - b.elapsed_ms).max(0)).min()
    }

    fn ask(&mut self, id: BindingId) {
        let b = &mut self.model.bindings[id];
        b.inflight = true;
        b.elapsed_ms = 0;
        self.shell.expand(&b.template, b.ttl, Tag::Binding(id));
    }

    fn answered(&mut self, id: BindingId, value: String) {
        let b = &mut self.model.bindings[id];
        b.inflight = false;
        if std::mem::take(&mut b.stale) {
            self.shell.invalidate(&b.template);
            self.ask(id);
            return;
        }
        if b.hold_ms > 0 && b.resolved {
            return;
        }
        let same = b.resolved && b.value == value;
        let changed = self.model.answer(id, value);
        if !same || changed != Changed::default() {
            self.dirty = true;
        }
        self.apply(&changed);
    }

    fn apply(&mut self, changed: &Changed) {
        self.history_dirty |= changed.history;
        self.layout_dirty |= changed.layout;
        for id in &changed.removed {
            self.pictures.remove(id);
            if self.focus == Focus::Item(*id) {
                self.focus = Focus::None;
            }
            if self.pointer.down_item == Some(*id) {
                self.pointer.down_item = None;
            }
        }
        if let Some(id) = changed.picture {
            self.load_picture(id);
        }
        if changed.layout {
            // (a gallery's new buttons)
            let new: Vec<ItemId> = self
                .model
                .items
                .iter()
                .filter(|(id, i)| {
                    matches!(&i.kind, Kind::Button(b) if b.picture.is_some())
                        && !self.pictures.contains_key(id)
                })
                .map(|(&id, _)| id)
                .collect();
            for id in new {
                self.load_picture(id);
            }
        }
    }

    /// Shows the picture `id` has now.
    fn load_picture(&mut self, id: ItemId) {
        let Some(item) = self.model.items.get(&id) else {
            return;
        };
        let path = match &item.kind {
            Kind::Image(_) => self.model.text(item),
            Kind::Player(p) => &p.track.cover,
            Kind::Button(Button {
                picture: Some(picture),
                ..
            }) => picture,
            _ => return,
        };
        let image = self
            .pictures
            .entry(id)
            .or_insert_with(|| WebImageComponent::with_cache_lifetime(PICTURE_CACHE_S));
        // emptied first: a cover that cannot be had would leave the
        // previous one
        image.set_image("", false);
        if !path.is_empty() {
            image.set_image(path, false);
        }
    }

    fn load_logos(&mut self) {
        for (&id, item) in &mut self.model.items {
            let Kind::Qr(qr) = &mut item.kind else {
                continue;
            };
            let Some(card) = &mut qr.card else {
                continue;
            };
            if card.logo.is_empty() {
                continue;
            }
            if !std::path::Path::new(&card.logo).exists() {
                // (no room kept for it)
                card.logo.clear();
                continue;
            }
            let mut logo = ImageComponent::new();
            logo.set_image(&card.logo, false);
            self.logos.insert(id, logo);
        }
    }

    fn ask_again(&mut self, id: BindingId) {
        let b = &mut self.model.bindings[id];
        if !has_commands(&b.template) {
            return;
        }
        b.hold_ms = 0;
        self.shell.invalidate(&b.template);
        if b.inflight {
            b.stale = true;
        } else {
            self.ask(id);
        }
    }

    fn refresh_item(&mut self, id: ItemId) {
        for binding in self.model.bindings_of(id) {
            self.ask_again(binding);
        }
    }

    /// Reads every value again.
    fn refresh_all(&mut self) {
        for id in 0..self.model.bindings.len() {
            let b = &mut self.model.bindings[id];
            b.hold_ms = 0;
            if has_commands(&b.template) {
                self.shell.invalidate(&b.template);
                if !b.inflight {
                    self.ask(id);
                }
            }
        }
    }

    fn update_values(&mut self, delta: i32) {
        let closed = self.is_closed();
        for id in 0..self.model.bindings.len() {
            let tab = self.model.bindings[id].tab;
            let read = !closed && self.is_read(tab);
            let b = &mut self.model.bindings[id];
            b.hold_ms = (b.hold_ms - delta).max(0);
            if !read || b.inflight || !has_commands(&b.template) {
                continue;
            }
            b.elapsed_ms = b.elapsed_ms.saturating_add(delta);
            if !b.resolved || (b.refresh_ms > 0 && b.elapsed_ms >= b.refresh_ms) {
                self.ask(id);
            }
        }
    }

    /// The graphs off the screen go on, slower; the history is saved.
    fn update_history(&mut self, delta: i32) {
        self.history_ms = self.history_ms.saturating_add(delta);
        if self.history_ms >= HIDDEN_SAMPLE_MS {
            self.history_ms = 0;
            let graphs: Vec<BindingId> = self
                .model
                .items
                .values()
                .filter(|i| matches!(i.kind, Kind::Graph(_)))
                .filter_map(|i| i.value)
                .collect();
            for id in graphs {
                let b = &self.model.bindings[id];
                if !b.inflight && (self.is_closed() || !self.is_read(b.tab)) {
                    self.shell.invalidate(&b.template);
                    self.ask(id);
                }
            }
        }
        self.history_save_ms = self.history_save_ms.saturating_add(delta);
        if self.host == Host::Window
            && self.history_dirty
            && self.history_save_ms >= HISTORY_SAVE_MS
            && let Some(file) = &self.history
        {
            self.history_save_ms = 0;
            self.history_dirty = false;
            file.save(&self.model);
        }
    }

    fn take_replies(&mut self) {
        for reply in self.shell.take() {
            match reply {
                Reply::Text(Tag::Binding(id), value) => self.answered(id, value),
                Reply::Text(Tag::Document(id), path) => self.downloaded(id, &path),
                Reply::Text(Tag::SheetNames(n), text) => {
                    self.with_sheet(n, |sheet| sheet.names = Some(text));
                }
                Reply::Text(Tag::SheetArguments(n), text) => {
                    self.with_sheet(n, |sheet| sheet.arguments = Some(text));
                }
                Reply::Text(Tag::SheetChoice(n, i), text) => {
                    self.with_sheet(n, |sheet| sheet.choices[i] = Some(text));
                }
                Reply::Done(Tag::Action(id, after, update)) => {
                    self.action_done(id, &after, &update);
                }
                Reply::Text(Tag::Action(..), _) | Reply::Done(_) => {}
            }
        }
    }

    // Actions -----------------------------------------------------------------

    fn run_action(&mut self, id: ItemId, action: Action) {
        if action.command.is_empty() {
            return;
        }
        if action.after == "bcc_close" {
            self.close_actions.push(action.command);
            self.close();
            return;
        }
        if let Some(item) = self.model.items.get_mut(&id) {
            item.running += 1;
        }
        let tag = Tag::Action(id, action.after, action.update);
        self.shell.run(&action.command, Some(tag));
    }

    fn action_done(&mut self, id: ItemId, after: &str, update: &[String]) {
        if let Some(item) = self.model.items.get_mut(&id) {
            item.running = item.running.saturating_sub(1);
            if item.running > 0 {
                // read back while other presses wait, the value would jump
                return;
            }
        }
        self.refresh_item(id);
        for name in update {
            if let Some(other) = self.model.by_name(name) {
                self.refresh_item(other);
            }
        }
        match after.trim() {
            "" | "bcc_close" => {}
            "bcc_refresh" => self.refresh_all(),
            "bcc_rescreen" => {
                #[cfg(feature = "sdl")]
                {
                    self.rescreen = true;
                }
                if self.host == Host::Window {
                    self.close();
                }
            }
            command => {
                let inner = command.strip_prefix("${").and_then(|c| c.strip_suffix('}'));
                self.shell.run(inner.unwrap_or(command), None);
            }
        }
    }

    fn show_pending(&mut self, id: ItemId, value: &str) {
        if let Some(b) = self.model.items.get(&id).and_then(|i| i.value) {
            self.model.bindings[b].show_pending(value);
            self.dirty = true;
        }
    }

    /// Where a slider is, 0 to 1.
    fn slider_fraction(&self, id: ItemId) -> f32 {
        let item = &self.model.items[&id];
        let Kind::Slider(s) = &item.kind else {
            return 0.0;
        };
        let held = self.pointer.drag == Drag::Slider(id);
        let value = if held {
            s.target
        } else {
            super::model::first_number(self.model.text(item)).unwrap_or(s.min)
        };
        if s.max <= s.min {
            return 0.0;
        }
        ((value - s.min) / (s.max - s.min)).clamp(0.0, 1.0)
    }

    /// Moves a slider to `value`, shown before its command applied it.
    fn set_slider(&mut self, id: ItemId, value: f32) {
        let Some(item) = self.model.items.get(&id) else {
            return;
        };
        let Kind::Slider(s) = &item.kind else {
            return;
        };
        let current = super::model::first_number(self.model.text(item)).unwrap_or(s.min);
        let mut value = value.max(s.min).min(s.max);
        #[allow(clippy::cast_possible_truncation)]
        let command = if s.set.is_empty() {
            let steps = ((value - current) / s.step).round();
            if steps == 0.0 {
                return;
            }
            value = (current + steps * s.step).max(s.min).min(s.max);
            let step = if steps > 0.0 {
                &s.increase
            } else {
                &s.decrease
            };
            match steps.abs() as i32 {
                1 => step.clone(),
                n => format!("i=0; while [ $i -lt {n} ]; do {step}; i=$((i+1)); done"),
            }
        } else {
            s.set
                .replace("{value}", &(value.round() as i32).to_string())
        };
        let action = item.action(&command);
        #[allow(clippy::cast_possible_truncation)]
        self.show_pending(id, &(value.round() as i32).to_string());
        self.run_action(id, action);
    }

    fn step_slider(&mut self, id: ItemId, dir: i32) {
        let Some(item) = self.model.items.get(&id) else {
            return;
        };
        if let Kind::Slider(s) = &item.kind {
            let current = super::model::first_number(self.model.text(item)).unwrap_or(s.min);
            #[allow(clippy::cast_precision_loss)]
            let value = current + dir as f32 * s.step;
            self.set_slider(id, value);
        }
    }

    /// Left and right on an element.
    fn adjust(&mut self, id: ItemId, dir: i32) {
        let Some(item) = self.model.items.get_mut(&id) else {
            return;
        };
        let value = item.value.map_or("", |b| &self.model.bindings[b].value);
        match &mut item.kind {
            Kind::Slider(_) => {
                self.step_slider(id, dir);
                self.repeat = Some((dir, REPEAT_DELAY_MS + REPEAT_MS));
            }
            Kind::Cycler(c) if c.is_static() => {
                let n = c.choices.len();
                let next = match c.pending.or_else(|| c.position(value)) {
                    Some(i) if dir > 0 => (i + 1) % n,
                    Some(i) => (i + n - 1) % n,
                    None if dir > 0 => 0,
                    None => n - 1,
                };
                c.pending = Some(next);
                c.apply_in_ms = CYCLER_APPLY_MS;
            }
            Kind::Cycler(_) => self.open_sheet(id),
            Kind::Button(_) => self.move_horizontal(id, dir),
            Kind::Player(p) => {
                p.button = p
                    .button
                    .saturating_add_signed(dir as isize)
                    .min(PLAYER_BUTTONS - 1);
            }
            _ => {}
        }
    }

    /// Applies the choice made with left and right.
    fn commit_cycler(&mut self, id: ItemId) {
        let Some(item) = self.model.items.get_mut(&id) else {
            return;
        };
        let Kind::Cycler(c) = &mut item.kind else {
            return;
        };
        c.apply_in_ms = 0;
        let Some((name, action)) = c.pending.take().and_then(|i| c.choices.get(i).cloned()) else {
            return;
        };
        self.show_pending(id, &name);
        self.run_action(id, action);
    }

    /// The confirm button, or a touch, on an element.
    fn activate(&mut self, id: ItemId) {
        let Some(item) = self.model.items.get(&id) else {
            return;
        };
        if !self.model.is_enabled(item) {
            return;
        }
        match &item.kind {
            Kind::Button(b) => match &b.press {
                Press::Open => self.open_document(id),
                Press::Toggle { on, off } => {
                    let turn_on = !is_on(self.model.text(item));
                    let action = item.action(if turn_on { on } else { off });
                    self.show_pending(id, if turn_on { "true" } else { "" });
                    self.run_action(id, action);
                }
                Press::Run {
                    command,
                    confirm: Some(question),
                } => {
                    let question = match question.as_str() {
                        "" if item.label.ends_with('?') => item.label.clone(),
                        "" => format!("{}?", item.label),
                        question => question.to_owned(),
                    };
                    self.confirm(id, &question, item.action(command));
                }
                Press::Run { command, .. } => self.run_action(id, item.action(command)),
            },
            Kind::Player(p) => {
                let action = item.action(&p.commands[p.button]);
                if let Some(Kind::Player(p)) = self.model.items.get_mut(&id).map(|i| &mut i.kind)
                    && p.button == 1
                {
                    p.track.playing = !p.track.playing;
                }
                self.run_action(id, action);
            }
            Kind::Cycler(c) if c.pending.is_some() => self.commit_cycler(id),
            Kind::Cycler(_) => self.open_sheet(id),
            _ => {}
        }
    }

    /// Asks before running `action`; NO is selected.
    fn confirm(&mut self, id: ItemId, question: &str, action: Action) {
        let gui = self.id();
        let yes = move || {
            let action = action.clone();
            window::defer(move || {
                with_card(gui, |card| {
                    card.run_action(id, action);
                    card.keep_running();
                });
            });
        };
        let dialog = GuiMsgBox::new_ex(
            question,
            tr("YES"),
            Some(Rc::new(yes)),
            tr("NO"),
            None,
            "",
            None,
        );
        dialog.select_button(1);
        window::push_gui(gui_component::make(dialog));
        self.note_above();
    }

    // Documents ---------------------------------------------------------------

    fn open_document(&mut self, id: ItemId) {
        let Some(item) = self.model.items.get_mut(&id) else {
            return;
        };
        let Kind::Button(button) = &mut item.kind else {
            return;
        };
        let value = item.value.map_or("", |b| &self.model.bindings[b].value);
        let address = value.trim().to_owned();
        if address.is_empty() || button.loading {
            return;
        }
        if !address.starts_with("http://") && !address.starts_with("https://") {
            let label = item.label.clone();
            show_document(&label, &address);
            self.note_above();
            return;
        }
        button.loading = true;
        let target = document_file(&address);
        let (to, from) = (shell::quote(&target), shell::quote(&address));
        // ES bug fixed: the 30 s given to curl were cut to the 3 s of every
        // command
        self.shell.ask(
            &format!("curl -sfL --max-time 30 -o {to} {from} && echo {to}"),
            DOWNLOAD_TIMEOUT + Duration::from_secs(1),
            Tag::Document(id),
        );
    }

    fn downloaded(&mut self, id: ItemId, path: &str) {
        self.dirty = true;
        let Some(item) = self.model.items.get_mut(&id) else {
            return;
        };
        if let Kind::Button(button) = &mut item.kind {
            button.loading = false;
        }
        if self.is_closing() {
            return;
        }
        let item = &self.model.items[&id];
        if path.is_empty() {
            message(&format!(
                "{}\n{}",
                tr("Unable to download"),
                self.model.text(item).trim()
            ));
        } else {
            show_document(&item.label, path);
        }
        self.note_above();
    }

    // Focus -------------------------------------------------------------------

    fn select_tab(&mut self, tab: usize) {
        self.tab_chosen = true;
        if tab == self.tab {
            return;
        }
        self.tab = tab;
        self.scroll = 0.0;
        if self.focus != Focus::Tabs {
            self.focus = Focus::None;
        }
        self.repeat = None;
        self.sheet = None;
        self.layout_dirty = true;
    }

    fn next_tab(&mut self, dir: isize) {
        let tabs = &self.layout.tabs;
        if tabs.len() < 2 {
            return;
        }
        let at = tabs.iter().position(|&t| t == self.tab).unwrap_or(0);
        let next = at.wrapping_add(tabs.len()).wrapping_add_signed(dir) % tabs.len();
        self.select_tab(tabs[next]);
    }

    fn move_vertical(&mut self, dir: i32) {
        let first = self.layout.reachable.first().copied();
        let has_buttons = !self.layout.header_buttons.is_empty();
        let has_tabs = self.layout.tabs.len() > 1;
        match self.focus {
            Focus::Tabs => {
                if dir > 0 && has_buttons {
                    self.focus = Focus::Header(0);
                } else if dir > 0
                    && let Some(first) = first
                {
                    self.focus = Focus::Item(first);
                }
            }
            Focus::Header(_) => {
                if dir < 0 && has_tabs {
                    self.focus = Focus::Tabs;
                } else if dir > 0
                    && let Some(first) = first
                {
                    self.focus = Focus::Item(first);
                    self.show_focused();
                }
            }
            // ES bug fixed: from a tab with nothing to select, up reaches
            // the buttons and the tabs too
            Focus::None if dir < 0 => self.leave_top(has_buttons, has_tabs),
            Focus::None => {
                self.focus = first.map_or(Focus::None, Focus::Item);
                if first.is_none() {
                    self.scroll = self.layout.max_scroll();
                }
            }
            Focus::Item(id) => {
                if let Some(next) = self.item_beside(id, dir) {
                    self.focus = Focus::Item(next);
                    self.show_focused();
                } else if dir < 0 {
                    self.leave_top(has_buttons, has_tabs);
                } else {
                    // what follows the last line that can be used
                    self.scroll = self.layout.max_scroll();
                }
            }
        }
    }

    /// Up from the first line.
    fn leave_top(&mut self, has_buttons: bool, has_tabs: bool) {
        if has_buttons {
            self.focus = Focus::Header(0);
        } else if has_tabs {
            self.focus = Focus::Tabs;
        } else {
            return;
        }
        self.scroll = 0.0;
    }

    /// The nearest element of the next line that has one.
    fn item_beside(&self, id: ItemId, dir: i32) -> Option<ItemId> {
        let l = &self.layout;
        let row_of = |id: ItemId| l.place(id).row.unwrap_or(0);
        let from = l.place(id);
        let row = l
            .reachable
            .iter()
            .map(|&i| row_of(i))
            .filter(|r| (r - row_of(id)) * dir > 0)
            .min_by_key(|r| r * dir)?;
        let is_button = matches!(self.model.items[&id].kind, Kind::Button(_));
        let middle = |r: Rect| 2 * r.x + r.w;
        // from a whole line, the first one
        let x = if is_button { middle(from.rect) } else { 0 };
        l.reachable
            .iter()
            .copied()
            .filter(|&i| row_of(i) == row)
            .min_by_key(|&i| (middle(l.place(i).rect) - x).abs())
    }

    fn move_horizontal(&mut self, id: ItemId, dir: i32) {
        let l = &self.layout;
        let from = l.place(id);
        let distance = |i: ItemId| (l.place(i).rect.x - from.rect.x) * dir;
        let next = l
            .reachable
            .iter()
            .copied()
            .filter(|&i| l.place(i).row == from.row && distance(i) > 0)
            .min_by_key(|&i| distance(i));
        if let Some(next) = next {
            self.focus = Focus::Item(next);
        }
    }

    /// Scrolls to the selected element.
    #[allow(clippy::cast_precision_loss)]
    fn show_focused(&mut self) {
        let Focus::Item(id) = self.focus else {
            return;
        };
        let rect = self.layout.place(id).rect;
        let (top, bottom) = (rect.y as f32, (rect.y + rect.h) as f32);
        let view = self.layout.view_h();
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + view {
            self.scroll = bottom - view;
        }
        self.scroll = self.scroll.clamp(0.0, self.layout.max_scroll());
    }

    fn press_horizontal(&mut self, dir: i32) {
        match self.focus {
            Focus::Header(i) => {
                let last = self.layout.header_buttons.len().saturating_sub(1);
                let next = i.saturating_add_signed(dir as isize).min(last);
                self.focus = Focus::Header(next);
            }
            Focus::Tabs => self.next_tab(dir as isize),
            Focus::Item(id) => self.adjust(id, dir),
            Focus::None => {}
        }
    }

    fn press_ok(&mut self) {
        match self.focus {
            Focus::Header(i) => {
                if let Some(&id) = self.layout.header_buttons.get(i) {
                    self.activate(id);
                }
            }
            Focus::Tabs => self.move_vertical(1),
            Focus::Item(id) => self.activate(id),
            Focus::None => {}
        }
    }

    // Pointer -----------------------------------------------------------------

    /// A point of the screen on the card.
    #[allow(clippy::cast_precision_loss)]
    fn on_card(&self, x: i32, y: i32) -> Vec2 {
        let card = self.layout.card;
        Vec2::new(
            (x - card.x) as f32,
            (y - card.y) as f32 - self.card_offset(),
        )
    }

    /// The point in the content of the tab, when it is over it.
    fn in_content(&self, p: Vec2) -> Option<Vec2> {
        let top = self.layout.top();
        (p.y >= top && p.y <= top + self.layout.view_h())
            .then(|| Vec2::new(p.x, p.y - top + self.scroll))
    }

    fn item_at(&self, p: Vec2) -> Option<ItemId> {
        let l = &self.layout;
        if p.y >= l.tabs_h && p.y < l.top() {
            let hit = |id: &&ItemId| contains(l.place(**id).rect, p);
            return l.header_buttons.iter().find(hit).copied();
        }
        let p = self.in_content(p)?;
        l.reachable
            .iter()
            .copied()
            .find(|&id| contains(l.place(id).rect, p))
    }

    #[allow(clippy::cast_precision_loss)]
    fn slider_at(&self, id: ItemId, x: f32) -> f32 {
        let item = &self.model.items[&id];
        let Kind::Slider(s) = &item.kind else {
            return 0.0;
        };
        let (start, width) = self.slider_track(id);
        let f = ((x - start) / width.max(1.0)).clamp(0.0, 1.0);
        s.min + f * (s.max - s.min)
    }

    fn press_pointer(&mut self, p: Vec2, y: i32) {
        self.show_focus = false;
        self.pointer = Pointer {
            drag: Drag::Pending,
            down: p,
            down_scroll: self.sheet.as_ref().map_or(self.scroll, |s| s.scroll),
            down_item: if self.sheet.is_some() {
                None
            } else {
                self.item_at(p)
            },
            last_y: y,
            last_ticks: ticks(),
            velocity: 0.0,
        };
        mouse::set_mouse_capture(self.id());
    }

    #[allow(clippy::cast_precision_loss)]
    fn release_pointer(&mut self, p: Vec2) {
        mouse::release_mouse_capture();
        match std::mem::replace(&mut self.pointer.drag, Drag::None) {
            Drag::Slider(id) => {
                if let Some(Kind::Slider(s)) = self.model.items.get(&id).map(|i| &i.kind) {
                    self.set_slider(id, s.target);
                }
            }
            Drag::Dismiss | Drag::Scroll if self.drag_offset < 0.0 => {
                if self.is_thrown() {
                    self.slide_out(true);
                }
            }
            Drag::Pending => self.click(p),
            Drag::None | Drag::Dismiss | Drag::Scroll => {}
        }
    }

    /// The card is let go far enough, or fast enough, to leave.
    #[allow(clippy::cast_precision_loss)]
    fn is_thrown(&self) -> bool {
        let unit = self.look.unit;
        let still = ticks() - self.pointer.last_ticks > 80;
        let velocity = if still { 0.0 } else { self.pointer.velocity };
        self.drag_offset < -0.2 * self.layout.card.h as f32
            || (self.drag_offset < -0.5 * unit && velocity < -0.015 * unit)
    }

    #[allow(clippy::cast_precision_loss)]
    fn click(&mut self, p: Vec2) {
        if self.sheet.is_some() {
            self.click_sheet(p);
            return;
        }
        let card = self.layout.card;
        if p.x < 0.0 || p.x > card.w as f32 || p.y > card.h as f32 {
            self.close();
            return;
        }
        let tabs = self.layout.tab_rects.iter().zip(&self.layout.tabs);
        if let Some((_, &tab)) = tabs.into_iter().find(|(r, _)| contains(**r, p)) {
            self.select_tab(tab);
            return;
        }
        let Some(id) = self.item_at(p) else {
            return;
        };
        let header = self.layout.header_buttons.iter().position(|&b| b == id);
        self.focus = header.map_or(Focus::Item(id), Focus::Header);
        match &self.model.items[&id].kind {
            Kind::Slider(_) => self.set_slider(id, self.slider_at(id, p.x)),
            Kind::Cycler(_) => self.open_sheet(id),
            Kind::Player(_) => {
                let buttons = self.player_buttons(id);
                let hit = self
                    .in_content(p)
                    .and_then(|p| buttons.iter().position(|&b| contains(b, p)));
                if let Some(hit) = hit {
                    if let Some(Kind::Player(player)) =
                        self.model.items.get_mut(&id).map(|i| &mut i.kind)
                    {
                        player.button = hit;
                    }
                    self.activate(id);
                }
            }
            _ => self.activate(id),
        }
    }

    /// What the finger does, once it moved enough to tell.
    #[allow(clippy::cast_precision_loss)]
    fn start_drag(&mut self, d: Vec2) -> Option<Drag> {
        let unit = self.look.unit;
        let (dx, dy) = (d.x.abs(), d.y.abs());
        if dx < 0.35 * unit && dy < 0.35 * unit {
            return None;
        }
        if self.sheet.is_some() {
            return Some(Drag::Scroll);
        }
        let l = &self.layout;
        let down = self.pointer.down.y;
        let on_chrome = down < l.top() || down > l.card.h as f32 - l.handle_h - l.footer_h;
        let held = self.pointer.down_item.filter(|id| {
            let kind = self.model.items.get(id).map(|i| &i.kind);
            dx > dy && matches!(kind, Some(Kind::Slider(_)))
        });
        if let Some(id) = held {
            return Some(Drag::Slider(id));
        }
        if d.y < 0.0 && (on_chrome || l.max_scroll() <= 0.0) {
            return Some(Drag::Dismiss);
        }
        if dx > 1.5 * dy && dx > 1.2 * unit && !on_chrome {
            self.next_tab(if d.x < 0.0 { 1 } else { -1 });
            // (one tab per gesture; the rest of it scrolls from the top)
            self.pointer.down_scroll = 0.0;
        }
        Some(Drag::Scroll)
    }

    #[allow(clippy::cast_precision_loss)]
    fn move_pointer(&mut self, x: i32, y: i32) {
        if self.pointer.drag == Drag::None {
            return;
        }
        self.dirty = true;
        let was_dragged = self.drag_offset < 0.0;
        let now = ticks();
        if now > self.pointer.last_ticks {
            let elapsed = (now - self.pointer.last_ticks) as f32;
            let velocity = (y - self.pointer.last_y) as f32 / elapsed;
            self.pointer.velocity = 0.6 * velocity + 0.4 * self.pointer.velocity;
            self.pointer.last_y = y;
            self.pointer.last_ticks = now;
        }
        // the card follows the finger: the move is told from where the
        // card was
        let mut p = self.on_card(x, y);
        p.y += self.drag_offset.min(0.0);
        let d = p - self.pointer.down;
        if self.pointer.drag == Drag::Pending {
            let Some(drag) = self.start_drag(d) else {
                return;
            };
            self.pointer.drag = drag;
            self.ensure_layout();
        }
        match self.pointer.drag {
            Drag::Scroll => {
                let wanted = self.pointer.down_scroll - d.y;
                if let Some(sheet) = &mut self.sheet {
                    sheet.scroll = wanted.max(0.0);
                } else {
                    // after the end of the content, the card itself goes up
                    let most = self.layout.max_scroll();
                    self.scroll = wanted.clamp(0.0, most);
                    self.drag_offset = (most - wanted).min(0.0);
                }
            }
            Drag::Slider(id) => {
                let target = self.slider_at(id, p.x);
                if let Some(Kind::Slider(s)) = self.model.items.get_mut(&id).map(|i| &mut i.kind) {
                    s.target = target;
                }
            }
            Drag::Dismiss => self.drag_offset = d.y.min(0.0),
            Drag::None | Drag::Pending => {}
        }
        if (self.drag_offset < 0.0) != was_dragged {
            self.update_help_prompts();
        }
    }

    // Animation ---------------------------------------------------------------

    /// The bars of the player shown, and the recorder they need.
    #[allow(clippy::cast_precision_loss)]
    fn update_players(&mut self, delta: i32) {
        let mut listening = false;
        let recorded = self.spectrum.levels();
        for id in &self.layout.shown {
            let Some(item) = self.model.items.get(id) else {
                continue;
            };
            let Kind::Player(p) = &item.kind else {
                continue;
            };
            let moving = p.track.playing && self.model.shows_bars(p);
            if !moving && p.bars <= 0.0 {
                continue;
            }
            listening |= moving;
            if let Some(Kind::Player(p)) = self.model.items.get_mut(id).map(|i| &mut i.kind) {
                move_bars(p, moving, recorded, delta as f32);
            }
            self.dirty = true;
        }
        if listening && !self.is_closing() {
            self.spectrum.start();
        } else {
            self.spectrum.stop();
        }
    }

    fn update_items(&mut self, delta: i32) {
        let mut commit = Vec::new();
        for (&id, item) in &mut self.model.items {
            // the value shown stays while its command runs
            if item.running > 0
                && let Some(b) = item.value
            {
                let b = &mut self.model.bindings[b];
                b.hold_ms = b.hold_ms.max(300);
            }
            if let Kind::Cycler(c) = &mut item.kind
                && c.pending.is_some()
            {
                c.apply_in_ms -= delta;
                if c.apply_in_ms <= 0 {
                    commit.push(id);
                }
            }
        }
        for id in commit {
            self.commit_cycler(id);
        }
        if !self.is_closed() {
            for picture in self.pictures.values_mut() {
                picture.update(delta);
            }
        }
    }

    fn update_repeat(&mut self, delta: i32) {
        let Some((dir, mut left)) = self.repeat else {
            return;
        };
        let Focus::Item(id) = self.focus else {
            self.repeat = None;
            return;
        };
        left -= delta;
        while left <= 0 {
            left += REPEAT_MS;
            self.step_slider(id, dir);
        }
        self.repeat = Some((dir, left));
    }
}

/// Moves the bars of `p` towards the levels heard, or by themselves.
#[allow(clippy::cast_precision_loss)]
fn move_bars(
    p: &mut super::model::Player,
    moving: bool,
    recorded: Option<[f32; BANDS]>,
    delta: f32,
) {
    #[allow(clippy::cast_possible_truncation)]
    {
        p.bars_ms = p.bars_ms.wrapping_add(delta as i32);
    }
    let fade = delta / BARS_FADE_MS;
    p.bars = if moving {
        (p.bars + fade).min(1.0)
    } else {
        (p.bars - fade).max(0.0)
    };
    let t = p.bars_ms as f32 / 1000.0;
    for (i, band) in p.bands.iter_mut().enumerate() {
        let n = i as f32;
        let target = recorded.map_or_else(
            || {
                0.5 + 0.22 * (t * (2.1 + 0.73 * n) + 1.7 * n).sin()
                    + 0.18 * (t * (5.3 + 1.1 * n) + n).sin()
                    + 0.1 * (11.7 * t + 2.3 * n).sin()
            },
            |levels| levels[i],
        );
        let time = if target > *band {
            BARS_RISE_MS
        } else {
            BARS_FALL_MS
        };
        *band += (target - *band) * (delta / time).min(1.0);
    }
}

#[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)]
fn ticks() -> i32 {
    get_ticks() as i32
}

#[allow(clippy::cast_precision_loss)]
fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.x as f32 && p.x < (r.x + r.w) as f32 && p.y >= r.y as f32 && p.y < (r.y + r.h) as f32
}

fn message(text: &str) {
    window::push_gui(gui_component::make(GuiMsgBox::new(text)));
}

/// Runs `f` on the card `id`; false when it is gone.
pub fn with_card(id: ComponentId, f: impl FnOnce(&mut GuiControlCenter)) -> bool {
    let shown = window::gui_stack()
        .into_iter()
        .find(|gui| gui.try_borrow().is_ok_and(|gui| gui.id() == id));
    let Some(gui) = shown else {
        return false;
    };
    let mut gui = gui.borrow_mut();
    let Some(card) = (*gui).as_any_mut().downcast_mut::<GuiControlCenter>() else {
        return false;
    };
    f(card);
    true
}

/// Where the document at `address` is downloaded: its viewer is chosen by
/// its extension.
fn document_file(address: &str) -> String {
    let name = address.split('?').next().unwrap_or("");
    let name = name.rsplit('/').next().unwrap_or("");
    let extension = name.rfind('.').map_or("", |at| &name[at..]);
    let extension = if extension.len() <= 5 { extension } else { "" };
    format!("/tmp/es-controlcenter-doc{extension}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Document {
    Pdf,
    Comic,
    Picture,
    Text,
}

/// What the document is, by its extension, else by its first bytes;
/// `None` for an empty one.
fn document_kind(path: &str, head: &[u8]) -> Option<Document> {
    let extension = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'));
    let extension = extension.map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    match extension.as_str() {
        "pdf" => return Some(Document::Pdf),
        "cbz" => return Some(Document::Comic),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" => return Some(Document::Picture),
        "txt" | "log" | "md" | "conf" | "cfg" | "ini" | "json" | "xml" | "yaml" | "yml" => {
            return Some(Document::Text);
        }
        _ => {}
    }
    let starts = |magic: &[u8]| head.starts_with(magic);
    let webp = starts(b"RIFF") && head.get(8..12) == Some(b"WEBP");
    if starts(b"%PDF") {
        Some(Document::Pdf)
    } else if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        Some(Document::Comic)
    } else if starts(b"\x89PNG")
        || starts(b"\xff\xd8\xff")
        || starts(b"GIF8")
        || starts(b"BM")
        || webp
    {
        Some(Document::Picture)
    } else {
        (!head.is_empty()).then_some(Document::Text)
    }
}

/// Opens the viewer of the document `path`, titled `label`.
fn show_document(label: &str, path: &str) {
    use std::io::Read;

    let mut head = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(16).read_to_end(&mut head));
    if read.is_err() {
        message(&format!("{}\n{path}", tr("File not found")));
        return;
    }
    let kind = document_kind(path, &head);
    let extension = match kind {
        Some(Document::Pdf) => ".pdf",
        Some(Document::Comic) => ".cbz",
        Some(Document::Picture) => ".png",
        Some(Document::Text) | None => "",
    };
    // the viewers need the extension
    let has_extension = path.rsplit('/').next().is_some_and(|n| n.contains('.'));
    let mut file = path.to_owned();
    if !has_extension && !extension.is_empty() {
        file += extension;
        if let Err(e) = std::fs::rename(path, &file) {
            log::warn!("ControlCenter: {path}: {e}");
            path.clone_into(&mut file);
        }
    }
    match kind {
        Some(Document::Pdf | Document::Comic) if gui_image_viewer::can_show_document(&file) => {
            gui_image_viewer::show_document(&file);
        }
        Some(Document::Picture) => gui_image_viewer::show_image(&file, true),
        Some(Document::Text) => {
            window::push_gui(gui_component::make(GuiTextViewer::new(label, &file)));
        }
        _ => message(&format!("{}\n{path}", tr("Unsupported document"))),
    }
}

impl GuiComponent for GuiControlCenter {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.layout_dirty = true;
    }

    fn on_show(&mut self) {
        // (the fonts and textures may be other ones)
        self.texts.clear();
        self.layout_dirty = true;
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.dirty = true;
        // (on top again)
        self.above.clear();
        if self.is_closing() {
            return true;
        }
        self.ensure_layout();
        if config.get_device_id() != DEVICE_MOUSE {
            self.show_focus = true;
        }
        let pressed = input.value != 0;
        if config.is_mapped_to("hotkey", input) {
            self.hotkey_down = pressed;
        } else if self.hotkey_down && pressed && config.is_mapped_to("start", input) {
            self.close_actions.push(QUIT_GAME.to_owned());
            self.close();
            return true;
        }
        if self.sheet.is_some() {
            self.sheet_input(config, input);
            self.keep_running();
            return true;
        }
        let left = config.is_mapped_like("left", input);
        if left || config.is_mapped_like("right", input) {
            self.repeat = None;
            if pressed {
                self.press_horizontal(if left { -1 } else { 1 });
            }
        } else if !pressed {
            return true;
        } else if config.is_mapped_to(button_back(), input) || config.is_mapped_to("start", input) {
            self.close();
        } else if config.is_mapped_to("pageup", input) || config.is_mapped_to("l2", input) {
            self.next_tab(-1);
        } else if config.is_mapped_to("pagedown", input) || config.is_mapped_to("r2", input) {
            self.next_tab(1);
        } else if config.is_mapped_like("up", input) {
            self.move_vertical(-1);
        } else if config.is_mapped_like("down", input) {
            self.move_vertical(1);
        } else if config.is_mapped_to(button_ok(), input) {
            self.press_ok();
        }
        self.keep_running();
        true
    }

    fn update(&mut self, delta_time: i32) {
        self.base.update_self(delta_time);
        self.update_slide(delta_time);
        if self.is_closed() && self.host == Host::Frontend {
            self.hold(false);
            return;
        }
        self.update_history(delta_time);
        self.take_replies();
        self.update_values(delta_time);
        self.update_items(delta_time);
        self.update_repeat(delta_time);
        self.ensure_layout();
        self.update_players(delta_time);
        self.keep_running();
        if self.dirty {
            frame_elision::request();
            if self.host == Host::Frontend {
                self.dirty = false;
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if self.is_closed() {
            return;
        }
        self.ensure_layout();
        let trans = *parent_trans * self.get_transform();
        self.render_card(&trans);
    }

    fn hit_test(&mut self, _x: i32, _y: i32, _trans: &Transform, hits: &mut HitTest) -> bool {
        hits.push_self();
        true
    }

    fn on_mouse_click(&mut self, button: i32, pressed: bool, x: i32, y: i32) -> Option<bool> {
        self.dirty = true;
        if button != 1 || self.is_closing() {
            return Some(true);
        }
        self.ensure_layout();
        let p = self.on_card(x, y);
        if pressed {
            self.press_pointer(p, y);
        } else {
            self.release_pointer(p);
        }
        self.keep_running();
        Some(true)
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        self.move_pointer(x, y);
    }

    #[allow(clippy::cast_precision_loss)]
    fn on_mouse_wheel(&mut self, delta: i32) -> bool {
        self.dirty = true;
        self.ensure_layout();
        let by = delta as f32 * self.look.row;
        if let Some(sheet) = &mut self.sheet {
            sheet.scroll = (sheet.scroll - by).max(0.0);
        } else {
            self.scroll = (self.scroll - by).clamp(0.0, self.layout.max_scroll());
        }
        true
    }

    fn get_help_style(&mut self) -> HelpStyle {
        let mut style = HelpStyle::new();
        let font = self.help_font.clone();
        if self.fit_content {
            let (l, pad) = (&self.layout, self.look.pad);
            #[allow(clippy::cast_precision_loss)]
            let (x, bottom) = (l.card.x as f32, (l.card.y + l.card.h) as f32);
            let y = bottom - l.handle_h - l.help_h + (l.help_h - font.get_height(1.0)) / 2.0;
            style.position = Vec2::new(x + pad, y);
            style.origin = Vec2::ZERO;
        }
        style.font = Some(font);
        style
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        // the window draws them: not on a card that moves
        if self.slide != Slide::In(1.0) || self.drag_offset < 0.0 {
            return Vec::new();
        }
        vec![
            ("up/down/left/right".to_owned(), tr("CHOOSE").to_owned()),
            (button_ok().to_owned(), tr("SELECT").to_owned()),
            (button_back().to_owned(), tr("CLOSE").to_owned()),
        ]
    }
}

#[cfg(test)]
mod tests;
