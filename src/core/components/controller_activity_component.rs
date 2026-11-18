//! Batocera's `ControllerActivityComponent` and `BatteryIndicatorComponent`
//! (P2, P3, P4): the window's status indicators.
//!
//! * The controller activity bar (bottom left): one item per player's
//!   controller (a square, a disc for a wheel, or the theme's icons) that
//!   lights up for 150 ms when the controller sends a button or hat
//!   input (the hotkey in its own color), the controller's battery level
//!   after it when known, and one item per light gun (lit while a gun
//!   button is held).
//! * The battery indicator (top right): the network icon while connected,
//!   then the device battery icon and, with `ShowBattery` = `text`, its
//!   percentage.
//!
//! Not an ES file; re-implemented from Batocera's behavior. Batocera reads
//! the players, the guns and the battery texts every frame, and a watcher
//! thread polls the battery and the network every 5 seconds. Here the
//! owner ([`window_overlays`]) hands over the players, the network and
//! battery states when they change (read at most once a minute, see
//! there), the layout (positions, text caches) is computed only then, and
//! a frame only picks colors and draws: no allocation per frame.
//!
//! [`window_overlays`]: super::window_overlays

use std::rc::Rc;

use super::rectangle_component::rounded_rect_strip;
use super::system_status::BatteryInfo;
use crate::core::gui_component::{GuiComponent, GuiComponentBase, apply_theme_base};
use crate::core::input_config::{DEVICE_MOUSE, Input, InputConfig, InputType};
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer::{self, Vertex};
use crate::core::resources::font::{Alignment, FONT_PATH_REGULAR, Font, TextCache};
use crate::core::resources::resource_manager;
use crate::core::resources::texture_resource::TextureResource;
use crate::core::theme_data::{ThemeData, theme_flags};

/// `ActivityView::CONTROLLERS`.
pub const CONTROLLERS: u32 = 1;
/// `ActivityView::BATTERY`.
pub const BATTERY: u32 = 2;
/// `ActivityView::NETWORK`.
pub const NETWORK: u32 = 4;
/// `ActivityView::PLANEMODE` (read from themes; the targets have no plane
/// mode, so it is never shown).
pub const PLANEMODE: u32 = 8;

/// `MAX_PLAYERS`.
pub const MAX_PLAYERS: usize = 8;

/// `PLAYER_PAD_TIME_MS`: how long a controller stays lit after an input.
pub const PLAYER_PAD_TIME_MS: i32 = 150;

/// The battery icons, in Batocera's order: in charge, full (> 75 %),
/// 75 (> 50 %), 50 (> 25 %), 25 (> 5 %), empty.
const BATTERY_ICONS: [&str; 6] = [
    ":/battery/incharge.svg",
    ":/battery/full.svg",
    ":/battery/75.svg",
    ":/battery/50.svg",
    ":/battery/25.svg",
    ":/battery/empty.svg",
];

/// The theme properties of the battery icons, same order.
const BATTERY_PROPS: [&str; 6] = ["incharge", "full", "at75", "at50", "at25", "empty"];

/// `ShowBattery`: what the battery indicator shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShowBattery {
    /// `""`.
    #[default]
    No,
    /// `icon`.
    Icon,
    /// `text`: the icon and the percentage.
    Text,
}

impl ShowBattery {
    /// From the setting's value.
    pub fn from_setting(value: &str) -> Self {
        match value {
            "" => Self::No,
            "text" => Self::Text,
            _ => Self::Icon,
        }
    }
}

/// What the settings ask the indicators to show (read by the owner when
/// they may have changed, never per frame).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IndicatorSettings {
    /// `ShowControllerActivity`.
    pub controller_activity: bool,
    /// `ShowControllerBattery` (with the activity).
    pub controller_battery: bool,
    /// `ShowNetworkIndicator`.
    pub network: bool,
    /// `ShowBattery`.
    pub battery: ShowBattery,
}

/// A player's controller (Batocera's `PlayerDeviceInfo` as the bar uses
/// it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadInfo {
    /// ES's device id, matched against the inputs.
    pub device_id: i32,
    pub is_wheel: bool,
    /// Percent, `-1` when the driver reports none, `sysfs::BATTERY_CHARGING`
    /// (`-2`) while it charges (not shown either).
    pub battery_level: i32,
}

/// `PlayerPad`.
#[derive(Debug, Clone, Copy, Default)]
struct PlayerPad {
    info: Option<PadInfo>,
    /// 0 idle, 1 input, 2 hotkey.
    key_state: u8,
    time_out: i32,
}

/// What an item of the layout draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Pad(usize),
    Gun,
    Network,
    Battery,
}

/// An item of the layout: its left edge, the glyph, and the text drawn
/// after it (a controller's or the device's battery level).
struct Item {
    x: f32,
    glyph: Glyph,
    /// The disc of a wheel without an icon (colors updated in place).
    strip: Vec<Vertex>,
    text: Option<TextCache>,
    text_color: u32,
}

/// `ControllerActivityComponent`; [`ControllerActivityComponent::battery_indicator`]
/// makes Batocera's `BatteryIndicatorComponent`.
pub struct ControllerActivityComponent {
    base: GuiComponentBase,
    /// `mView`: the `CONTROLLERS`, `BATTERY`, `NETWORK` bits.
    view: u32,
    spacing: f32,
    horizontal_alignment: Alignment,
    color_shift: u32,
    activity_color: u32,
    hotkey_color: u32,

    pad_texture: Option<Rc<TextureResource>>,
    gun_texture: Option<Rc<TextureResource>>,
    wheel_texture: Option<Rc<TextureResource>>,
    network_image: Option<Rc<TextureResource>>,
    /// The battery icon paths (empty: none), see [`BATTERY_ICONS`].
    battery_paths: [String; 6],
    battery_image: Option<Rc<TextureResource>>,
    current_battery_texture: String,

    pads: [PlayerPad; MAX_PLAYERS],
    /// Light guns (not mice) and whether one of their buttons is held.
    guns: usize,
    gun_pressed: bool,
    network_connected: bool,
    battery: BatteryInfo,
    settings: IndicatorSettings,

    battery_font: Option<Rc<Font>>,
    items: Vec<Item>,
    dirty: bool,
}

impl ControllerActivityComponent {
    /// `ControllerActivityComponent(window)`: the controller bar.
    pub fn new() -> Self {
        let mut c = Self {
            base: GuiComponentBase::new(),
            view: CONTROLLERS,
            spacing: 0.0,
            horizontal_alignment: Alignment::Left,
            color_shift: 0xFFFFFF99,
            activity_color: 0xFF3675CA,
            hotkey_color: 0x0000FF66,
            pad_texture: None,
            gun_texture: None,
            wheel_texture: None,
            network_image: None,
            battery_paths: Default::default(),
            battery_image: None,
            current_battery_texture: String::new(),
            pads: [PlayerPad::default(); MAX_PLAYERS],
            guns: 0,
            gun_pressed: false,
            network_connected: false,
            battery: BatteryInfo::default(),
            settings: IndicatorSettings::default(),
            battery_font: None,
            items: Vec::new(),
            dirty: true,
        };
        c.init();
        c
    }

    /// `BatteryIndicatorComponent(window)`: the network and battery
    /// indicator at the top right.
    pub fn battery_indicator() -> Self {
        let mut c = Self::new();
        c.init_battery_indicator();
        c
    }

    /// `ControllerActivityComponent::init`.
    fn init(&mut self) {
        self.battery_font = None;
        self.view = CONTROLLERS;
        self.color_shift = 0xFFFFFF99;
        self.activity_color = 0xFF3675CA;
        self.hotkey_color = 0x0000FF66;
        self.pad_texture = None;
        self.gun_texture = None;
        self.wheel_texture = None;
        self.horizontal_alignment = Alignment::Left;
        let sh = renderer::get_screen_height() as f32;
        self.spacing = (sh / 200.0).trunc();

        let item_size = sh / 100.0;
        let n = MAX_PLAYERS as f32;
        let size = Vec2::new(item_size * n + self.spacing * (n - 1.0), item_size);
        self.base.set_size_raw(size);

        let margin = (sh / 280.0).trunc();
        self.base.position = Vec3::new(margin, sh - size.y - margin, 0.0);
        self.dirty = true;
    }

    /// `BatteryIndicatorComponent::init`.
    fn init_battery_indicator(&mut self) {
        self.init();
        self.horizontal_alignment = Alignment::Right;

        let (sw, sh) = (
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        if crate::core::theme_data::environment().small_screen {
            self.set_position(sw * 0.915, sh * 0.013, 0.0);
            self.set_size(sw * 0.07, sh * 0.07);
        } else {
            self.set_position(sw * 0.955, sh * 0.0125, 0.0);
            self.set_size(sw * 0.033, sh * 0.033);
        }

        self.view = BATTERY;
        for (path, icon) in self.battery_paths.iter_mut().zip(BATTERY_ICONS) {
            *path = if resource_manager::file_exists(icon) {
                resource_manager::get_resource_path(icon)
            } else {
                String::new()
            };
        }
        if resource_manager::file_exists(":/network.svg") {
            self.view |= NETWORK;
            self.network_image = Some(svg_texture(&resource_manager::get_resource_path(
                ":/network.svg",
            )));
        }
        self.rasterize();
        self.update_battery_image();
    }

    /// `mView`.
    #[cfg(test)]
    pub fn view(&self) -> u32 {
        self.view
    }

    /// The settings the indicators follow.
    pub fn set_settings(&mut self, settings: IndicatorSettings) {
        if self.settings != settings {
            self.settings = settings;
            self.dirty = true;
        }
    }

    /// The players' controllers, player 1 first.
    pub fn set_pads(&mut self, pads: &[Option<PadInfo>]) {
        for (i, pad) in self.pads.iter_mut().enumerate() {
            let info = pads.get(i).copied().flatten();
            if pad.info != info {
                pad.info = info;
                pad.key_state = 0;
                pad.time_out = 0;
                self.dirty = true;
            }
        }
    }

    /// Whether a controller of these players sends inputs with `device_id`.
    pub fn has_pad(&self, device_id: i32) -> bool {
        self.pads
            .iter()
            .any(|p| p.info.is_some_and(|i| i.device_id == device_id))
    }

    /// The number of light guns (mice excluded).
    pub fn set_guns(&mut self, guns: usize) {
        if self.guns != guns {
            self.guns = guns;
            self.dirty = true;
        }
    }

    /// `NetworkStateWatcher::isConnected`.
    pub fn set_network_connected(&mut self, connected: bool) {
        if self.network_connected != connected {
            self.network_connected = connected;
            self.dirty = true;
        }
    }

    /// `BatteryLevelWatcher::getBatteryInfo` (`updateBatteryInfo`).
    pub fn set_battery_info(&mut self, info: BatteryInfo) {
        if (self.view & BATTERY) == 0 {
            return;
        }
        if self.battery != info {
            self.battery = info;
            self.update_battery_image();
            self.dirty = true;
        }
    }

    /// Whether anything is lit (frames are needed to turn it off).
    pub fn is_animating(&self) -> bool {
        self.pads.iter().any(|p| p.time_out > 0)
    }

    /// The part of `updateBatteryInfo` choosing the icon.
    fn update_battery_image(&mut self) {
        if !self.battery.has_battery {
            return;
        }
        let [incharge, full, at75, at50, at25, empty] = &self.battery_paths;
        let level = self.battery.level;
        let tx_name = if self.battery.is_charging && !incharge.is_empty() {
            incharge
        } else if level > 75 && !full.is_empty() {
            full
        } else if level > 50 && !at75.is_empty() {
            at75
        } else if level > 25 && !at50.is_empty() {
            at50
        } else if level > 5 && !at25.is_empty() {
            at25
        } else {
            empty
        };
        if self.current_battery_texture != *tx_name {
            self.current_battery_texture = tx_name.clone();
            self.battery_image = if tx_name.is_empty() {
                None
            } else {
                let tex = svg_texture(tx_name);
                rasterize_texture(&tex, self.get_size().y);
                Some(tex)
            };
        }
    }

    /// The size the icons are rasterized at (`onSizeChanged`).
    fn rasterize(&self) {
        let h = self.get_size().y;
        for tex in [
            &self.pad_texture,
            &self.gun_texture,
            &self.wheel_texture,
            &self.network_image,
            &self.battery_image,
        ]
        .into_iter()
        .flatten()
        {
            rasterize_texture(tex, h);
        }
    }

    /// The left edge of each item and the text caches: Batocera's
    /// `render` up to the drawing, run when something it depends on
    /// changed.
    fn layout(&mut self) {
        self.dirty = false;
        self.items.clear();

        let size = self.get_size();
        let sz_w = size.y;
        let sz_h = size.y;
        let spacing = self.spacing;
        let small = crate::core::theme_data::environment().small_screen;
        let show_activity = (self.view & CONTROLLERS) != 0 && self.settings.controller_activity;
        let show_pad_battery = show_activity && self.settings.controller_battery;
        let show_network = self.settings.network
            && (self.view & NETWORK) != 0
            && self.network_connected
            && self.network_image.is_some();
        let show_battery = (self.view & BATTERY) != 0
            && self.battery.has_battery
            && self.battery_image.is_some()
            && self.settings.battery != ShowBattery::No;

        let need_font = (show_pad_battery
            && self
                .pads
                .iter()
                .any(|p| p.info.is_some_and(|i| i.battery_level >= 0)))
            || (show_battery && self.settings.battery == ShowBattery::Text);
        if !need_font {
            self.battery_font = None;
        } else if self.battery_font.is_none() {
            let font_size = sz_h * if small { 0.55 } else { 0.70 };
            self.battery_font = Some(Font::get(font_size as i32, FONT_PATH_REGULAR));
        }

        // the widths, as Batocera sums them before drawing
        let mut items_width = 0.0;
        let mut text_offset = 0.0;
        let pad_text = |level: i32| format!("{level}% ");
        if show_activity {
            for pad in &self.pads {
                let Some(info) = pad.info else { continue };
                items_width += sz_w + spacing;
                if show_pad_battery
                    && info.battery_level >= 0
                    && let Some(font) = &self.battery_font
                {
                    let sz = font.size_text(&pad_text(info.battery_level), 1.0);
                    items_width += sz.x + spacing;
                    text_offset = size.y / 2.0 - sz.y / 2.0;
                }
            }
            items_width += (sz_w + spacing) * self.guns as f32;
        }
        if show_network {
            items_width += sz_w + spacing;
        }
        let battery_text = format!("{}%", self.battery.level);
        if show_battery {
            items_width += sz_w + spacing;
            if self.settings.battery == ShowBattery::Text
                && let Some(font) = &self.battery_font
            {
                let sz = font.size_text(&battery_text, 1.0);
                items_width += sz.x + spacing;
                text_offset = size.y / 2.0 - sz.y / 2.0;
            }
        }

        let mut x = match self.horizontal_alignment {
            Alignment::Center => size.x / 2.0 - items_width / 2.0,
            Alignment::Right => size.x - items_width,
            _ => 0.0,
        };

        let text_cache = |font: &Rc<Font>, text: &str, x: f32, color: u32| {
            font.build_text_cache(
                text,
                Vec2::new(x, text_offset),
                color,
                size.x,
                Alignment::Left,
                1.0,
            )
        };

        if show_activity {
            for (idx, pad) in self.pads.iter().enumerate() {
                let Some(info) = pad.info else { continue };
                let strip = if info.is_wheel && self.wheel_texture.is_none() {
                    rounded_rect_strip(x, 0.0, sz_w, sz_h, sz_w / 2.0, self.color_shift)
                } else {
                    Vec::new()
                };
                let mut item = Item {
                    x,
                    glyph: Glyph::Pad(idx),
                    strip,
                    text: None,
                    text_color: self.color_shift,
                };
                x += sz_w + spacing;
                if show_pad_battery
                    && info.battery_level >= 0
                    && let Some(font) = &self.battery_font
                {
                    let text = pad_text(info.battery_level);
                    item.text = Some(text_cache(font, &text, x, self.color_shift));
                    x += font.size_text(&text, 1.0).x + spacing;
                }
                self.items.push(item);
            }
            for _ in 0..self.guns {
                self.items.push(Item {
                    x,
                    glyph: Glyph::Gun,
                    strip: Vec::new(),
                    text: None,
                    text_color: self.color_shift,
                });
                x += sz_w + spacing;
            }
        }

        if show_network {
            self.items.push(Item {
                x,
                glyph: Glyph::Network,
                strip: Vec::new(),
                text: None,
                text_color: self.color_shift,
            });
            x += sz_w + spacing;
        }

        if show_battery {
            let mut item = Item {
                x,
                glyph: Glyph::Battery,
                strip: Vec::new(),
                text: None,
                text_color: self.color_shift,
            };
            x += sz_w + spacing;
            if self.settings.battery == ShowBattery::Text
                && let Some(font) = &self.battery_font
            {
                item.text = Some(text_cache(font, &battery_text, x, self.color_shift));
            }
            self.items.push(item);
        }
    }

    /// The color of a glyph this frame.
    fn glyph_color(&self, glyph: Glyph) -> u32 {
        match glyph {
            Glyph::Pad(i) => match self.pads[i].key_state {
                1 => self.activity_color,
                2 => self.hotkey_color,
                _ => self.color_shift,
            },
            Glyph::Gun if self.gun_pressed => self.activity_color,
            _ => self.color_shift,
        }
    }

    /// The texture of a glyph, if any.
    fn glyph_texture(&self, glyph: Glyph) -> Option<&Rc<TextureResource>> {
        match glyph {
            Glyph::Pad(i) => {
                if self.pads[i].info.is_some_and(|p| p.is_wheel) {
                    self.wheel_texture.as_ref()
                } else {
                    self.pad_texture.as_ref()
                }
            }
            Glyph::Gun => self.gun_texture.as_ref(),
            Glyph::Network => self.network_image.as_ref(),
            Glyph::Battery => self.battery_image.as_ref(),
        }
    }

    /// `getTextureSize`: the texture fitted into the component's size.
    fn texture_size(&self, texture: &TextureResource) -> Vec2 {
        let physical = texture.get_size();
        if physical.x == 0 || physical.y == 0 {
            return Vec2::ZERO;
        }
        fit_size(
            Vec2::new(physical.x as f32, physical.y as f32),
            self.get_size(),
        )
    }

    /// `renderTexture`: the texture centered in a `w` wide slot at `x`.
    fn render_texture(&self, x: f32, w: f32, texture: &TextureResource, color: u32) {
        // bound first: an SVG gets its size when it is loaded
        if !texture.bind() {
            return;
        }
        // Batocera loads these icons `linear` (filtered with its rendering
        // only)
        renderer::set_texture_linear(true);
        texture.update_texture_size();
        let sz = self.texture_size(texture);
        if sz.x == 0.0 || sz.y == 0.0 {
            renderer::bind_texture(None);
            return;
        }
        let top = self.get_size().y / 2.0 - sz.y / 2.0;
        let left = x + w / 2.0 - sz.x / 2.0;
        // Batocera bug fixed: its quad ends at `sz.y` instead of
        // `top + sz.y`, squashing an icon shorter than the bar
        let verts = [
            Vertex::new(Vec2::new(left, top), Vec2::new(0.0, 1.0), color),
            Vertex::new(Vec2::new(left, top + sz.y), Vec2::new(0.0, 0.0), color),
            Vertex::new(Vec2::new(left + sz.x, top), Vec2::new(1.0, 1.0), color),
            Vertex::new(
                Vec2::new(left + sz.x, top + sz.y),
                Vec2::new(1.0, 0.0),
                color,
            ),
        ];
        renderer::draw_triangle_strips(&verts);
        renderer::bind_texture(None);
    }
}

impl Default for ControllerActivityComponent {
    fn default() -> Self {
        Self::new()
    }
}

/// An SVG icon texture (`TextureResource::get(path, false, true)`).
fn svg_texture(path: &str) -> Rc<TextureResource> {
    TextureResource::get(path, false, false, true, true)
}

/// `rasterizeAt(heightPx, heightPx)`.
fn rasterize_texture(texture: &TextureResource, height: f32) {
    if height > 0.0 {
        let px = height.round() as usize;
        texture.rasterize_at(px, px);
    }
}

/// `getTextureSize`'s arithmetic: `image` scaled to fit `target`, keeping
/// its aspect ratio.
pub fn fit_size(image: Vec2, target: Vec2) -> Vec2 {
    let texture = image;
    let mut size = image;
    let scale = Vec2::new(target.x / image.x, target.y / image.y);
    if scale.x < scale.y {
        size.x *= scale.x;
        size.y = (size.y * scale.x).round().min(target.y);
    } else {
        size.y = (size.y * scale.y).round();
        size.x = ((size.y / texture.y) * texture.x).min(target.x);
    }
    size
}

impl GuiComponent for ControllerActivityComponent {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_position_changed(&mut self) {
        self.dirty = true;
    }

    fn on_size_changed(&mut self) {
        self.battery_font = None;
        self.rasterize();
        self.dirty = true;
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        let device = config.get_device_id();
        if device == DEVICE_MOUSE && input.r#type == InputType::Button && self.guns > 0 {
            // a gun's trigger or second button (`isLButtonDown` /
            // `isRButtonDown`)
            self.gun_pressed = input.value != 0;
            return false;
        }
        if device >= 0 && matches!(input.r#type, InputType::Button | InputType::Hat) {
            let state = if config.is_mapped_to("hotkeyenable", input) {
                2
            } else {
                1
            };
            if let Some(pad) = self
                .pads
                .iter_mut()
                .find(|p| p.info.is_some_and(|i| i.device_id == device))
            {
                pad.key_state = state;
                pad.time_out = PLAYER_PAD_TIME_MS;
            }
        }
        false
    }

    fn update(&mut self, delta_time: i32) {
        if (self.view & CONTROLLERS) != 0 {
            for pad in &mut self.pads {
                if pad.time_out == 0 {
                    continue;
                }
                pad.time_out -= delta_time;
                if pad.time_out <= 0 {
                    pad.time_out = 0;
                    pad.key_state = 0;
                }
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        if self.dirty {
            self.layout();
        }
        if self.items.is_empty() {
            return;
        }

        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);

        let size = self.get_size();
        let (sz_w, sz_h) = (size.y, size.y);
        for i in 0..self.items.len() {
            let glyph = self.items[i].glyph;
            let x = self.items[i].x;
            let color = self.glyph_color(glyph);
            if let Some(texture) = self.glyph_texture(glyph) {
                self.render_texture(x, sz_w, texture, color);
            } else if matches!(glyph, Glyph::Pad(_) | Glyph::Gun) {
                let item = &mut self.items[i];
                if item.strip.is_empty() {
                    renderer::draw_rect(x, 0.0, sz_w, sz_h, color, color);
                } else {
                    for v in &mut item.strip {
                        v.col = color;
                    }
                    renderer::bind_texture(None);
                    renderer::draw_triangle_strips(&item.strip);
                }
            }
            // the controllers' levels take their color, the device's stays
            let text_color = if matches!(glyph, Glyph::Pad(_)) {
                color
            } else {
                self.color_shift
            };
            let font = self.battery_font.clone();
            let item = &mut self.items[i];
            if let (Some(text), Some(font)) = (item.text.as_mut(), font) {
                if item.text_color != text_color {
                    item.text_color = text_color;
                    text.set_color(text_color);
                }
                font.render_text_cache(Some(text));
            }
        }
    }

    /// `applyTheme`: `init()` again, then the element of `view` named
    /// `element` (`controllerActivity` or `batteryIndicator` in the
    /// `screen` view of a `batocera` theme).
    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        let battery = (self.view & BATTERY) != 0;
        if battery {
            self.init_battery_indicator();
        } else {
            self.init();
        }
        apply_theme_base(self, theme, view, element, properties);

        let Some(elem) = theme.get_element(view, element, element) else {
            return;
        };
        use theme_flags::*;

        let texture = |prop: &str| -> Option<Option<Rc<TextureResource>>> {
            if !elem.has(prop) {
                return None;
            }
            let path = elem.get_string(prop);
            Some(resource_manager::file_exists(path).then(|| svg_texture(path)))
        };

        if properties & PATH != 0 {
            // Controllers
            for (prop, slot) in [
                ("imagePath", &mut self.pad_texture),
                ("gunPath", &mut self.gun_texture),
                ("wheelPath", &mut self.wheel_texture),
            ] {
                if let Some(Some(tex)) = texture(prop) {
                    *slot = Some(tex);
                }
            }
            // Wifi
            if let Some(tex) = texture("networkIcon") {
                if tex.is_some() {
                    self.view |= NETWORK;
                }
                self.network_image = tex;
            }
            // planeMode: no plane mode on the targets
            if let Some(Some(_)) = texture("planemodeIcon") {
                self.view |= PLANEMODE;
            }
            // Battery
            for (i, prop) in BATTERY_PROPS.iter().enumerate() {
                if elem.has(prop) && resource_manager::file_exists(elem.get_string(prop)) {
                    if i == 0 {
                        self.view |= BATTERY;
                    }
                    self.battery_paths[i] = elem.get_string(prop).to_owned();
                }
            }
        }

        if properties & COLOR != 0 {
            if elem.has("color") {
                self.color_shift = elem.get_uint("color");
            }
            if elem.has("activityColor") {
                self.activity_color = elem.get_uint("activityColor");
            }
            if elem.has("hotkeyColor") {
                self.hotkey_color = elem.get_uint("hotkeyColor");
            }
            if elem.has("itemSpacing") {
                self.spacing = elem.get_float("itemSpacing") * renderer::get_screen_width() as f32;
            }
        }

        if properties & ALIGNMENT != 0 && elem.has("horizontalAlignment") {
            self.horizontal_alignment = match elem.get_string("horizontalAlignment") {
                "left" => Alignment::Left,
                "right" => Alignment::Right,
                _ => Alignment::Center,
            };
        }

        self.on_size_changed();

        // Force update battery images
        self.current_battery_texture.clear();
        self.battery_image = None;
        self.update_battery_image();
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::input_config::DEVICE_KEYBOARD;

    fn pad(device_id: i32, battery_level: i32) -> Option<PadInfo> {
        Some(PadInfo {
            device_id,
            is_wheel: false,
            battery_level,
        })
    }

    fn joystick(device: i32) -> InputConfig {
        let cfg = InputConfig::new(device, "pad", "guid");
        cfg.map_input(
            "hotkeyenable",
            Input::new(device, InputType::Button, 8, 1, true),
        );
        cfg
    }

    fn on() -> IndicatorSettings {
        IndicatorSettings {
            controller_activity: true,
            controller_battery: true,
            network: true,
            battery: ShowBattery::Text,
        }
    }

    #[test]
    fn show_battery_values() {
        assert_eq!(ShowBattery::from_setting(""), ShowBattery::No);
        assert_eq!(ShowBattery::from_setting("icon"), ShowBattery::Icon);
        assert_eq!(ShowBattery::from_setting("text"), ShowBattery::Text);
    }

    #[test]
    fn fit_keeps_the_aspect_ratio() {
        assert_eq!(
            fit_size(Vec2::new(64.0, 64.0), Vec2::new(42.0, 24.0)),
            Vec2::new(24.0, 24.0)
        );
        assert_eq!(
            fit_size(Vec2::new(100.0, 50.0), Vec2::new(20.0, 40.0)),
            Vec2::new(20.0, 10.0)
        );
    }

    #[test]
    fn default_bar_is_at_the_bottom_left() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let c = ControllerActivityComponent::new();
        let size = c.get_size();
        // 720 / 100 per item, 720 / 200 (3) between items
        assert_eq!(size, Vec2::new(7.2 * 8.0 + 3.0 * 7.0, 7.2));
        assert_eq!(c.get_position(), Vec3::new(2.0, 720.0 - 7.2 - 2.0, 0.0));
        assert_eq!(c.view(), CONTROLLERS);
    }

    #[test]
    fn inputs_light_their_controller_then_time_out() {
        let _lock = test_util::settings_lock();
        test_util::screen();
        let mut c = ControllerActivityComponent::new();
        c.set_settings(on());
        c.set_pads(&[pad(3, -1), pad(5, 40)]);
        assert!(c.has_pad(5));
        assert!(!c.has_pad(4));

        let cfg = joystick(5);
        c.input(&cfg, Input::new(5, InputType::Button, 1, 1, true));
        assert_eq!(c.glyph_color(Glyph::Pad(1)), c.activity_color);
        assert_eq!(c.glyph_color(Glyph::Pad(0)), c.color_shift);
        assert!(c.is_animating());
        c.update(PLAYER_PAD_TIME_MS - 1);
        assert!(c.is_animating());
        c.update(1);
        assert!(!c.is_animating());
        assert_eq!(c.glyph_color(Glyph::Pad(1)), c.color_shift);

        // the hotkey has its own color; axes and keyboards light nothing
        c.input(&cfg, Input::new(5, InputType::Button, 8, 1, true));
        assert_eq!(c.glyph_color(Glyph::Pad(1)), c.hotkey_color);
        c.update(PLAYER_PAD_TIME_MS);
        c.input(&cfg, Input::new(5, InputType::Axis, 0, 1, true));
        assert!(!c.is_animating());
        let kb = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        c.input(
            &kb,
            Input::new(DEVICE_KEYBOARD, InputType::Key, 13, 1, true),
        );
        assert!(!c.is_animating());
    }

    #[test]
    fn layout_draws_one_item_per_controller_with_its_level() {
        let _lock = test_util::settings_lock();
        let rec = test_util::Recorder::install(1280, 720);
        let mut c = ControllerActivityComponent::new();
        c.set_settings(on());
        c.set_pads(&[pad(3, -1), None, pad(5, 40)]);
        c.set_guns(1);
        c.render(&Transform::IDENTITY);
        let glyphs: Vec<_> = c.items.iter().map(|i| i.glyph).collect();
        assert_eq!(glyphs, [Glyph::Pad(0), Glyph::Pad(2), Glyph::Gun]);
        assert!(c.items[0].text.is_none());
        assert!(c.items[1].text.is_some());
        // left aligned from 0, one slot of 7.2 + 3 per item
        assert_eq!(c.items[0].x, 0.0);
        assert!((c.items[1].x - 10.2).abs() < 1e-4);
        assert!(c.items[2].x > c.items[1].x + 10.2, "after the level text");
        assert!(!rec.frame().is_empty());

        // the activity off: nothing
        c.set_settings(IndicatorSettings::default());
        c.render(&Transform::IDENTITY);
        assert!(c.items.is_empty());
        assert!(rec.frame().is_empty());
    }

    #[test]
    fn battery_indicator_shows_network_then_battery() {
        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        let mut c = ControllerActivityComponent::battery_indicator();
        assert_eq!(c.horizontal_alignment, Alignment::Right);
        // the bundled icons
        assert_ne!(c.view() & NETWORK, 0, "network.svg is bundled");
        assert_ne!(c.view() & BATTERY, 0);
        c.set_settings(on());
        c.set_network_connected(true);
        c.set_battery_info(BatteryInfo {
            has_battery: true,
            level: 60,
            is_charging: false,
        });
        assert!(c.current_battery_texture.ends_with("75.svg"));
        c.render(&Transform::IDENTITY);
        let glyphs: Vec<_> = c.items.iter().map(|i| i.glyph).collect();
        assert_eq!(glyphs, [Glyph::Network, Glyph::Battery]);
        assert!(c.items[1].text.is_some());
        // right aligned: the items end at the component's right edge
        assert!(c.items[0].x < 0.0);

        c.set_battery_info(BatteryInfo {
            has_battery: true,
            level: 60,
            is_charging: true,
        });
        assert!(c.current_battery_texture.ends_with("incharge.svg"));
        c.set_battery_info(BatteryInfo {
            has_battery: true,
            level: 3,
            is_charging: false,
        });
        assert!(c.current_battery_texture.ends_with("empty.svg"));

        // ShowBattery icon only, network off, no battery: nothing left
        c.set_settings(IndicatorSettings {
            network: false,
            battery: ShowBattery::Icon,
            ..on()
        });
        c.render(&Transform::IDENTITY);
        assert_eq!(c.items.len(), 1);
        assert!(c.items[0].text.is_none());
        c.set_battery_info(BatteryInfo::default());
        c.render(&Transform::IDENTITY);
        assert!(c.items.is_empty());
    }

    #[test]
    fn a_theme_restyles_the_bar() {
        let _lock = test_util::settings_lock();
        let _rec = test_util::Recorder::install(1280, 720);
        let theme = test_util::theme_batocera(
            r#"<view name="screen"><controllerActivity name="controllerActivity">
                 <pos>0.5 0.5</pos><size>0.2 0.05</size>
                 <color>FF0000FF</color><activityColor>00FF00FF</activityColor>
                 <horizontalAlignment>center</horizontalAlignment>
               </controllerActivity></view>"#,
        );
        let mut c = ControllerActivityComponent::new();
        c.apply_theme(
            &theme,
            "screen",
            "controllerActivity",
            theme_flags::ALL ^ theme_flags::TEXT,
        );
        assert_eq!(c.get_position(), Vec3::new(640.0, 360.0, 0.0));
        assert_eq!(c.get_size(), Vec2::new(256.0, 36.0));
        assert_eq!(c.color_shift, 0xFF0000FF);
        assert_eq!(c.activity_color, 0x00FF00FF);
        assert_eq!(c.horizontal_alignment, Alignment::Center);
    }
}
