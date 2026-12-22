//! The drawing of the card.

// (x, y, w and h, and the canvas they are drawn on)
#![allow(clippy::many_single_char_names)]

use std::collections::HashMap;
use std::fmt::Write as _;

use super::layout::{Layout, Place, picture_height};
use super::look::{Fonts, Icon, Look, WARNING, with_alpha};
use super::texts::{Area, Texts};
use super::{Focus, GuiControlCenter};
use crate::app::control_center::model::{
    Button, Cycler, Graph, Item, ItemId, Kind, Model, PLAYER_BUTTONS, Player, Press, Qr, Slider,
    first_number, is_on,
};
use crate::app::control_center::spectrum::BANDS;
use crate::core::components::image_component::ImageComponent;
use crate::core::components::rectangle_component::push_rounded_rect;
use crate::core::components::web_image_component::WebImageComponent;
use crate::core::gui_component::GuiComponent;
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec2i, Vec3};
use crate::core::renderer::{self, Blend, Rect, Vertex};
use crate::core::resources::font::{Alignment, Font};

const NOTE: &str = "\u{F001}";
const LIVE: &str = "\u{F111}  ";
const PREVIOUS: &str = "\u{F048}";
const PLAY: &str = "\u{F04B}";
const PAUSE: &str = "\u{F04C}";
const NEXT: &str = "\u{F051}";

#[derive(Clone, Copy)]
enum Face {
    Title,
    Text,
    Footer,
    Sub,
    Player,
    Icons,
    PlayerIcons,
}

impl Face {
    fn of(self, fonts: &Fonts) -> &std::rc::Rc<Font> {
        match self {
            Self::Title => &fonts.title,
            Self::Text => &fonts.text,
            Self::Footer => &fonts.footer,
            Self::Sub => &fonts.sub,
            Self::Player => &fonts.player,
            Self::Icons => &fonts.icons,
            Self::PlayerIcons => &fonts.player_icons,
        }
    }
}

/// What the elements are drawn with.
struct Canvas<'a> {
    look: &'a mut Look,
    texts: &'a mut Texts,
    strip: &'a mut Vec<Vertex>,
    scratch: &'a mut String,
    trans: Transform,
}

impl Canvas<'_> {
    fn text(&mut self, face: Face, text: &str, area: Area, color: u32, align: Alignment) {
        let font = face.of(&self.look.fonts);
        self.texts.draw(font, text, area, color, align, &self.trans);
    }

    /// Draws what [`write`](Self::write) left.
    fn written(&mut self, face: Face, area: Area, color: u32, align: Alignment) {
        let font = face.of(&self.look.fonts);
        self.texts
            .draw(font, self.scratch, area, color, align, &self.trans);
    }

    /// Prepares a text without allocating.
    fn write(&mut self, text: std::fmt::Arguments<'_>) {
        self.scratch.clear();
        let _ = self.scratch.write_fmt(text);
    }

    fn width_of(&self, face: Face, text: &str) -> f32 {
        face.of(&self.look.fonts).size_text(text, 1.0).x
    }

    fn rect(&self, a: Area, color: u32) {
        self.gradient(a, color, color, false);
    }

    fn gradient(&self, a: Area, from: u32, to: u32, horizontal: bool) {
        renderer::set_matrix(&self.trans);
        renderer::draw_rect_ex(
            a.x,
            a.y,
            a.w,
            a.h,
            from,
            to,
            horizontal,
            Blend::SrcAlpha,
            Blend::OneMinusSrcAlpha,
        );
    }

    fn round(&mut self, a: Area, radius: f32, color: u32) {
        self.strip.clear();
        push_rounded_rect(self.strip, [a.x, a.y, a.w, a.h], radius, color);
        renderer::set_matrix(&self.trans);
        renderer::bind_texture(None);
        renderer::draw_triangle_strips(self.strip);
    }

    fn selector(&self, a: Area) {
        self.look.draw_selector(a.x, a.y, a.w, a.h, &self.trans);
    }

    /// A bar filled up to `fraction`.
    fn bar(&self, a: Area, fraction: f32) {
        let c = &self.look.colors;
        self.rect(a, c.track);
        let filled = Area::new(a.x, a.y, a.w * fraction, a.h);
        self.selector(filled);
    }

    fn icon(&mut self, icon: fn(&mut Look) -> &mut Icon, at: Vec2, height: f32, color: u32) -> f32 {
        icon(self.look).draw(at, height, color, &self.trans)
    }

    /// An image in the middle of `a`.
    fn image(image: &mut ImageComponent, a: Area) {
        fit(image, a.w, a.h);
        let size = image.get_size();
        image.set_position(a.x + (a.w - size.x) / 2.0, a.y + (a.h - size.y) / 2.0, 0.0);
    }

    fn picture(&self, picture: &mut WebImageComponent, a: Area) {
        Self::image(picture.image_mut(), a);
        picture.render(&self.trans);
    }

    /// The clip of `a`, cut at the top of the screen; false when nothing
    /// of it shows.
    #[allow(clippy::cast_possible_truncation)]
    fn clip(&self, a: Area) -> bool {
        let t = self.trans.translation();
        let (mut y, mut h) = ((t.y + a.y) as i32, a.h as i32);
        if y < 0 {
            h += y;
            y = 0;
        }
        if h <= 0 {
            return false;
        }
        renderer::push_clip_rect(Vec2i::new((t.x + a.x) as i32, y), Vec2i::new(a.w as i32, h));
        true
    }
}

/// Makes `image` fit in `w` by `h`.
fn fit(image: &mut ImageComponent, w: f32, h: f32) {
    // (no size yet: not loaded, or loaded since)
    image.set_max_size(w, h);
}

fn clock(seconds: i32) -> (i32, i32) {
    let s = seconds.max(0);
    (s / 60, s % 60)
}

/// How an element is drawn.
#[derive(Clone, Copy)]
struct State {
    focused: bool,
    disabled: bool,
    fg: u32,
}

/// The start and the width of a slider's line in `rect`.
#[allow(clippy::cast_precision_loss)]
fn slider_track(look: &Look, slider: &Slider, rect: Rect, label_w: f32) -> (f32, f32) {
    let w = rect.w as f32;
    let label = label_w.min(w * 0.4);
    let width = |text: &str| look.fonts.text.size_text(text, 1.0).x;
    let value = slider
        .names
        .iter()
        .map(|n| width(n))
        .fold(width("100%"), f32::max)
        + look.pad;
    (
        rect.x as f32 + label + look.pad,
        w - label - value - 3.0 * look.pad,
    )
}

/// The buttons of a player in `rect`, centered under its texts.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn player_buttons(look: &Look, rect: Rect) -> [Rect; PLAYER_BUTTONS] {
    let pad = look.pad;
    let (x, y, w, h) = (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32);
    let left = x + (h - 2.0 * pad) + 3.0 * pad;
    let width = x + w - pad - left;
    let (small, big, gap) = (1.5 * look.row, 1.9 * look.row, 1.2 * pad);
    let total = 2.0 * small + big + 2.0 * gap;
    let first = left + ((width - total) / 2.0).max(0.0);
    let middle = y + h - pad - big / 2.0;
    let square = |x: f32, side: f32| {
        Rect::new(
            x as i32,
            (middle - side / 2.0) as i32,
            side as i32,
            side as i32,
        )
    };
    [
        square(first, small),
        square(first + small + gap, big),
        square(first + small + big + 2.0 * gap, small),
    ]
}

impl GuiControlCenter {
    /// Where the line of the slider `id` starts, and its width.
    pub(super) fn slider_track(&self, id: ItemId) -> (f32, f32) {
        match self.model.items.get(&id).map(|i| &i.kind) {
            Some(Kind::Slider(s)) => {
                let rect = self.layout.place(id).rect;
                slider_track(&self.look, s, rect, self.layout.label_w)
            }
            _ => (0.0, 0.0),
        }
    }

    pub(super) fn player_buttons(&self, id: ItemId) -> [Rect; PLAYER_BUTTONS] {
        player_buttons(&self.look, self.layout.place(id).rect)
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(super) fn render_card(&mut self, trans: &Transform) {
        let offset = self.card_offset();
        let size = self.get_size();
        let shade = (1.0 + offset / self.hidden_offset()).clamp(0.0, 1.0);
        if self.fit_content {
            renderer::set_matrix(trans);
            let shade = (160.0 * shade) as u32;
            renderer::draw_rect(0.0, 0.0, size.x, size.y, shade, shade);
        }
        let mut card = *trans;
        card.translate(Vec3::new(
            self.layout.card.x as f32,
            self.layout.card.y as f32 + offset,
            0.0,
        ));

        let sheet = self.sheet.is_some();
        let focus = if self.show_focus && !sheet {
            self.focus
        } else {
            Focus::None
        };
        let held = match self.pointer.drag {
            super::Drag::Slider(id) => Some((id, self.slider_fraction(id))),
            _ => None,
        };
        let mut canvas = Canvas {
            look: &mut self.look,
            texts: &mut self.texts,
            strip: &mut self.strip,
            scratch: &mut self.scratch,
            trans: card,
        };
        let mut scene = Scene {
            model: &self.model,
            layout: &mut self.layout,
            pictures: &mut self.pictures,
            logos: &mut self.logos,
            tab: self.tab,
            focus,
            scroll: self.scroll,
            output_height: self.output_height,
            held,
        };
        scene.draw(&mut canvas);
        if sheet {
            self.render_sheet(&card);
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn render_sheet(&mut self, trans: &Transform) {
        let (r, visible) = self.sheet_rect();
        let scroll = self.sheet_scroll(visible);
        let title_h = self.sheet_title_h();
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        sheet.scroll = scroll;
        let mut c = Canvas {
            look: &mut self.look,
            texts: &mut self.texts,
            strip: &mut self.strip,
            scratch: &mut self.scratch,
            trans: *trans,
        };
        let colors = c.look.colors;
        let (row, pad, unit) = (c.look.row, c.look.pad, c.look.unit);
        let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        let card = self.layout.card;
        c.rect(
            Area::new(0.0, 0.0, card.w as f32, card.h as f32),
            0x0000_0080,
        );
        c.rect(Area::new(x - 1.0, y - 1.0, w + 2.0, h + 2.0), colors.track);
        c.rect(Area::new(x, y, w, h), with_alpha(colors.background, 0xFF));
        if let Some(item) = self.model.items.get(&sheet.item) {
            let area = Area::new(x + pad, y, w - 2.0 * pad, title_h);
            c.text(
                Face::Title,
                &item.caption,
                area,
                colors.title,
                Alignment::Center,
            );
        }
        let Some(options) = &sheet.options else {
            let area = Area::new(x, y + title_h, w, row);
            c.text(Face::Text, "...", area, colors.dim, Alignment::Center);
            return;
        };
        let seen = visible as f32 * row;
        if !c.clip(Area::new(x, y + title_h, w, seen)) {
            return;
        }
        for (i, (name, _)) in options.iter().enumerate() {
            let top = i as f32 * row - scroll;
            if top + row <= 0.0 || top >= seen {
                continue;
            }
            let line = Area::new(x, y + title_h + top, w, row);
            let selected = i == sheet.cursor && self.show_focus;
            if selected {
                c.selector(line);
            }
            let fg = if selected {
                colors.selected
            } else {
                colors.text
            };
            let mut icon_w = 0.0;
            if sheet.current == Some(i) {
                let side = 0.9 * unit;
                let width = c.look.icons.on.width(side);
                icon_w = width + pad;
                let at = Vec2::new(x + w - pad - width, line.y + (row - side) / 2.0);
                c.icon(|l| &mut l.icons.on, at, side, fg);
            }
            let area = Area::new(x + pad, line.y, w - 2.0 * pad - icon_w, row);
            c.text(Face::Text, name, area, fg, Alignment::Left);
        }
        renderer::pop_clip_rect();
    }
}

/// What is drawn.
struct Scene<'a> {
    model: &'a Model,
    layout: &'a mut Layout,
    pictures: &'a mut HashMap<ItemId, WebImageComponent>,
    logos: &'a mut HashMap<ItemId, ImageComponent>,
    tab: usize,
    /// What shows as selected.
    focus: Focus,
    scroll: f32,
    output_height: f32,
    /// The slider a finger holds, and where.
    held: Option<(ItemId, f32)>,
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
impl Scene<'_> {
    fn draw(&mut self, c: &mut Canvas<'_>) {
        let colors = c.look.colors;
        let (unit, pad) = (c.look.unit, c.look.pad);
        let (w, h) = (self.layout.card.w as f32, self.layout.card.h as f32);
        c.rect(Area::new(0.0, -2.0, w, h + 2.0), colors.background);
        let title = Area::new(pad, 0.0, w - 2.0 * pad, self.layout.title_h);
        c.text(
            Face::Title,
            tr("CONTROL CENTER"),
            title,
            colors.title,
            Alignment::Center,
        );
        self.draw_tabs(c);
        if self.layout.header_h > 0.0 {
            self.draw_header(c);
        }
        let top = self.layout.top();
        c.rect(Area::new(0.0, top - 1.0, w, 1.0), colors.separator);

        let view = self.layout.view_h();
        if c.clip(Area::new(0.0, top, w, view)) {
            for i in 0..self.layout.shown.len() {
                let id = self.layout.shown[i];
                let mut place = self.layout.place(id);
                let y = top - self.scroll + place.rect.y as f32;
                if y + place.rect.h as f32 >= top && y <= top + view {
                    // (whole pixels: the texts stay sharp)
                    place.rect.y = y as i32;
                    self.draw_item(c, id, place);
                }
            }
            renderer::pop_clip_rect();
            let hidden = self.layout.max_scroll();
            if hidden > 0.0 {
                let bar = unit.max(view * view / self.layout.content_h);
                let y = top + (view - bar) * (self.scroll / hidden);
                let bar = Area::new(w - 0.15 * unit, y, 0.1 * unit, bar);
                c.rect(bar, colors.scrollbar);
            }
        }
        if self.layout.footer_h > 0.0 {
            self.draw_footer(c);
        }
        let (hw, hh) = (2.4 * unit, (0.12 * unit).max(2.0));
        let y = h - self.layout.handle_h / 2.0 - hh / 2.0;
        c.rect(Area::new((w - hw) / 2.0, y, hw, hh), colors.track);
    }

    fn draw_tabs(&mut self, c: &mut Canvas<'_>) {
        self.layout.tab_rects.clear();
        let n = self.layout.tabs.len();
        if n < 2 {
            return;
        }
        let colors = c.look.colors;
        let (unit, pad) = (c.look.unit, c.look.pad);
        let card_w = self.layout.card.w as f32;
        let model = self.model;
        let width = |c: &Canvas<'_>, tab: usize| c.width_of(Face::Text, &model.tabs[tab].caption);
        let texts: f32 = self.layout.tabs.iter().map(|&t| width(c, t)).sum();
        // the gaps close before the tabs run off the card, which then
        // scrolls to the one shown
        let avail = card_w - 2.0 * pad;
        let gap = ((avail - texts) / n as f32).clamp(0.6 * unit, 1.6 * unit);
        let total = texts + gap * n as f32;
        let mut x = (card_w - total) / 2.0;
        let mut clipped = false;
        if total > avail {
            let before: f32 = self
                .layout
                .tabs
                .iter()
                .take_while(|&&t| t != self.tab)
                .map(|&t| width(c, t) + gap)
                .sum();
            let own = width(c, self.tab) + gap;
            x = (card_w / 2.0 - before - own / 2.0)
                .min(pad)
                .max(card_w - pad - total);
            clipped = c.clip(Area::new(pad, 0.0, avail, self.layout.tabs_h));
        }
        let y = self.layout.title_h;
        let h = self.layout.tabs_h - y;
        for &tab in &self.layout.tabs {
            let w = width(c, tab) + gap;
            let area = Area::new(x, y, w, h);
            let mut color = colors.dim;
            if tab == self.tab {
                color = colors.title;
                if self.focus == Focus::Tabs {
                    c.selector(area);
                    color = colors.selected;
                } else {
                    let line = (0.1 * unit).max(2.0);
                    c.selector(Area::new(
                        x + 0.5 * unit,
                        y + h - 0.2 * unit,
                        w - unit,
                        line,
                    ));
                }
            }
            c.text(
                Face::Text,
                &model.tabs[tab].caption,
                area,
                color,
                Alignment::Center,
            );
            let rect = Rect::new(x as i32, y as i32, w as i32, h as i32);
            self.layout.tab_rects.push(rect);
            x += w;
        }
        if clipped {
            renderer::pop_clip_rect();
        }
    }

    fn draw_header(&mut self, c: &mut Canvas<'_>) {
        let colors = c.look.colors;
        let (unit, pad) = (c.look.unit, c.look.pad);
        let (y, h) = (self.layout.tabs_h, self.layout.header_h);
        let mut right = self.layout.card.w as f32 - pad;
        for (i, &id) in self.layout.header_buttons.iter().enumerate() {
            let rect = self.layout.place(id).rect;
            let bh = c.look.fonts.sub.get_height(1.9);
            let area = Area::new(rect.x as f32, y + (h - bh) / 2.0, rect.w as f32, bh);
            let radius = 0.3 * unit;
            let focused = self.focus == Focus::Header(i);
            if focused {
                c.round(area, radius, colors.selector);
            } else {
                // (a theme's button image may be too faint to be seen)
                let inside = Area::new(area.x + 1.5, area.y + 1.5, area.w - 3.0, bh - 3.0);
                c.round(area, radius, with_alpha(colors.text, 0x90));
                c.round(inside, radius, with_alpha(colors.background, 0xFF));
                c.round(inside, radius, colors.track);
            }
            let color = if focused {
                colors.selected
            } else {
                colors.title
            };
            let text = &self.model.items[&id].chip;
            c.text(Face::Sub, text, area, color, Alignment::Center);
            right = right.min(area.x - 0.4 * unit);
        }

        let spacing = 1.2 * unit;
        let side = c.look.fonts.footer.get_height(1.0);
        let model = self.model;
        let parts = || {
            let shown = model.header.iter().filter(|&&id| model.is_visible(id));
            shown
                .map(|id| (id, &model.items[id]))
                .filter(|(_, item)| item.chip.is_empty())
        };
        let mut total = 0.0;
        for (_, item) in parts() {
            total += spacing;
            total += if matches!(item.kind, Kind::Image(_)) {
                side
            } else {
                write_line(c, model, item, "");
                c.width_of(Face::Footer, c.scratch)
            };
        }
        let mut x = pad.max(pad + f32::midpoint(right - pad - total, spacing));
        for (id, item) in parts() {
            if matches!(item.kind, Kind::Image(_)) {
                if let Some(picture) = self.pictures.get_mut(id) {
                    c.picture(picture, Area::new(x, y, side, h));
                }
                x += side + spacing;
                continue;
            }
            write_line(c, model, item, "");
            let w = c.width_of(Face::Footer, c.scratch).min(right - x);
            if w <= 0.0 {
                break;
            }
            let area = Area::new(x, y, w + 1.0, h);
            c.written(Face::Footer, area, colors.footer, Alignment::Left);
            x += w + spacing;
        }
    }

    fn draw_footer(&self, c: &mut Canvas<'_>) {
        let spacing = 1.2 * c.look.unit;
        let l = &*self.layout;
        let (w, h) = (l.card.w as f32, l.card.h as f32);
        let model = self.model;
        let parts = || {
            let shown = model.footer.iter().filter(|&&id| model.is_visible(id));
            shown.map(|id| &model.items[id])
        };
        let unit_of = |item: &Item| {
            if matches!(item.kind, Kind::Info(Some(_))) {
                "%"
            } else {
                ""
            }
        };
        let mut total = 0.0;
        for item in parts() {
            write_line(c, model, item, unit_of(item));
            total += c.width_of(Face::Footer, c.scratch) + spacing;
        }
        let mut x = c.look.pad.max(f32::midpoint(w - total, spacing));
        let y = h - l.handle_h - l.help_h - l.footer_h;
        let color = c.look.colors.footer;
        for item in parts() {
            write_line(c, model, item, unit_of(item));
            let w = c.width_of(Face::Footer, c.scratch);
            let area = Area::new(x, y, w + 1.0, l.footer_h);
            c.written(Face::Footer, area, color, Alignment::Left);
            x += w + spacing;
        }
    }

    fn draw_item(&mut self, c: &mut Canvas<'_>, id: ItemId, place: Place) {
        let model = self.model;
        let item = &model.items[&id];
        let colors = &c.look.colors;
        let disabled = !model.is_enabled(item);
        let focused = !disabled && self.focus == Focus::Item(id);
        let state = State {
            focused,
            disabled,
            fg: if focused {
                colors.selected
            } else if disabled {
                with_alpha(colors.text, (colors.text & 0xFF) / 3)
            } else {
                colors.text
            },
        };
        let r = place.rect;
        let a = Area::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        let value = model.text(item);
        match &item.kind {
            Kind::Button(b) if place.as_row => draw_row(c, item, b, value, a, state),
            Kind::Button(b) => {
                draw_tile(c, item, b, value, a, state, self.pictures.get_mut(&id));
            }
            Kind::Slider(s) => {
                let fraction = self.held.filter(|(held, _)| *held == id).map_or_else(
                    || {
                        let v = first_number(value).unwrap_or(s.min);
                        if s.max > s.min {
                            ((v - s.min) / (s.max - s.min)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    },
                    |(_, at)| at,
                );
                let track = slider_track(c.look, s, r, self.layout.label_w);
                draw_slider(c, item, s, fraction, track, a, state);
            }
            Kind::Cycler(cycler) => draw_cycler(c, item, cycler, value, a, state),
            Kind::Info(range) => draw_info(c, item, *range, value, a),
            Kind::Graph(g) => {
                let detail = g.detail.map_or("", |b| &model.bindings[b].value);
                draw_graph(c, item, g, detail, a);
            }
            Kind::Image(_) => {
                if let Some(picture) = self.pictures.get_mut(&id) {
                    c.picture(picture, a);
                }
            }
            Kind::Qr(qr) => {
                let wanted = super::layout::media_height(item, self.output_height);
                let wanted = wanted * self.output_height;
                draw_qr(c, qr, wanted, a, self.logos.get_mut(&id));
            }
            Kind::Player(p) => {
                let bars = !p.track.title.is_empty() && model.shows_bars(p);
                draw_player(c, p, bars, r, state, self.pictures.get_mut(&id));
            }
            Kind::Gallery { .. } => {}
        }
    }
}

/// `label value`.
fn write_line(c: &mut Canvas<'_>, model: &Model, item: &Item, unit: &str) {
    let space = if item.label.is_empty() { "" } else { " " };
    c.write(format_args!(
        "{}{space}{}{unit}",
        item.label,
        model.text(item)
    ));
}

/// The second line of a button, or its state.
fn second_line<'a>(item: &'a Item, b: &'a Button, value: &str, disabled: bool) -> &'a str {
    let toggle = matches!(b.press, Press::Toggle { .. });
    if disabled && !item.disabled_caption.is_empty() {
        &item.disabled_caption
    } else if toggle {
        tr(if !disabled && is_on(value) {
            "ON"
        } else {
            "OFF"
        })
    } else if b.loading {
        "..."
    } else {
        &b.sub_caption
    }
}

/// The switch at the right of `a`, its middle at `middle`; the width it
/// takes.
fn draw_switch(c: &mut Canvas<'_>, on: bool, a: Area, middle: f32, height: f32, color: u32) -> f32 {
    let icon: fn(&mut Look) -> &mut Icon = if on {
        |l| &mut l.icons.on
    } else {
        |l| &mut l.icons.off
    };
    let width = icon(c.look).width(height);
    let at = Vec2::new(a.x + a.w - c.look.pad - width, middle - height / 2.0);
    c.icon(icon, at, height, color);
    width + c.look.pad
}

fn draw_row(c: &mut Canvas<'_>, item: &Item, b: &Button, value: &str, a: Area, s: State) {
    let pad = c.look.pad;
    if s.focused {
        c.selector(a);
    }
    let toggle = matches!(b.press, Press::Toggle { .. });
    let mut icon_w = 0.0;
    if toggle {
        let on = !s.disabled && is_on(value);
        let height = 0.9 * c.look.unit;
        icon_w = draw_switch(c, on, a, a.y + a.h / 2.0, height, s.fg);
    }
    let sub = if b.loading { "..." } else { &b.sub_caption };
    let mut label = Area::new(a.x + pad, a.y, a.w - 2.0 * pad - icon_w, a.h);
    if !toggle && !sub.is_empty() && sub != item.caption {
        let half = a.w * 0.45;
        let right = Area::new(a.x + half, a.y, a.w * 0.55 - pad, a.h);
        c.text(Face::Text, sub, right, s.fg, Alignment::Right);
        label.w = half - pad;
    }
    c.text(Face::Text, &item.caption, label, s.fg, Alignment::Left);
}

fn draw_tile(
    c: &mut Canvas<'_>,
    item: &Item,
    b: &Button,
    value: &str,
    a: Area,
    s: State,
    picture: Option<&mut WebImageComponent>,
) {
    let colors = c.look.colors;
    let pad = c.look.pad;
    if s.focused {
        c.selector(a);
    } else if s.disabled {
        c.rect(a, with_alpha(colors.track, (colors.track & 0xFF) / 2));
    } else {
        c.rect(a, colors.track);
    }
    let sub_color = if s.focused {
        colors.selected
    } else if s.disabled {
        s.fg
    } else {
        colors.dim
    };
    let (x, w) = (a.x + pad, a.w - 2.0 * pad);
    if b.picture.is_some() {
        let ph = picture_height(a.w);
        if let Some(picture) = picture {
            let area = Area::new(x, a.y + pad / 2.0 + pad / 2.0, w, ph - pad);
            c.picture(picture, area);
        }
        let th = (a.h - ph) / 2.0;
        let label = Area::new(x, a.y + ph, w, th);
        c.text(Face::Text, &item.caption, label, s.fg, Alignment::Left);
        let sub = Area::new(x, a.y + ph + th * 0.9, w, th);
        c.text(Face::Sub, &b.sub_caption, sub, sub_color, Alignment::Left);
        return;
    }
    let mut icon_w = 0.0;
    if matches!(b.press, Press::Toggle { .. }) {
        let on = !s.disabled && is_on(value);
        let height = 0.95 * c.look.unit;
        icon_w = draw_switch(c, on, a, a.y + a.h * 0.7, height, s.fg);
    }
    let label = Area::new(x, a.y + a.h * 0.12, w, a.h * 0.42);
    c.text(Face::Text, &item.caption, label, s.fg, Alignment::Left);
    let sub = Area::new(x, a.y + a.h * 0.52, w - icon_w, a.h * 0.36);
    let text = second_line(item, b, value, s.disabled);
    c.text(Face::Sub, text, sub, sub_color, Alignment::Left);
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn draw_slider(
    c: &mut Canvas<'_>,
    item: &Item,
    slider: &Slider,
    fraction: f32,
    (tx, tw): (f32, f32),
    a: Area,
    s: State,
) {
    let pad = c.look.pad;
    if s.focused {
        c.selector(a);
    }
    let label = Area::new(a.x + pad, a.y, tx - a.x - 2.0 * pad, a.h);
    c.text(Face::Text, &item.caption, label, s.fg, Alignment::Left);
    let middle = a.y + a.h / 2.0;
    c.rect(Area::new(tx, middle - 1.0, tw, 2.0), s.fg);
    let side = 0.9 * c.look.unit;
    let knob = c.look.icons.knob.width(side);
    let at = Vec2::new(tx + tw * fraction - knob / 2.0, middle - side / 2.0);
    c.icon(|l| &mut l.icons.knob, at, side, s.fg);

    let value = (slider.min + fraction * (slider.max - slider.min)).round() as i32;
    let left = tx + tw + pad;
    let area = Area::new(left, a.y, a.x + a.w - pad - left + 1.0, a.h);
    let step = (value - slider.min as i32).max(0) as usize;
    if let Some(name) = slider.names.get(step).or(slider.names.last()) {
        c.text(Face::Text, name, area, s.fg, Alignment::Right);
    } else {
        c.write(format_args!("{value}{}", slider.unit));
        c.written(Face::Text, area, s.fg, Alignment::Right);
    }
}

fn draw_cycler(c: &mut Canvas<'_>, item: &Item, cycler: &Cycler, value: &str, a: Area, s: State) {
    let pad = c.look.pad;
    if s.focused {
        c.selector(a);
    }
    let half = a.w * 0.45;
    let label = Area::new(a.x + pad, a.y, half - pad, a.h);
    c.text(Face::Text, &item.caption, label, s.fg, Alignment::Left);

    let pending = cycler.pending.and_then(|i| cycler.choices.get(i));
    let value = pending.map_or(value, |(name, _)| name);
    let height = 0.7 * c.look.unit;
    let (left, right) = (a.x + half, a.x + a.w - pad);
    let y = a.y + (a.h - height) / 2.0;
    let end = Vec2::new(right - height, y);
    if cycler.is_static() {
        let aw = c.icon(|l| &mut l.icons.next, end, height, s.fg);
        c.icon(|l| &mut l.icons.previous, Vec2::new(left, y), height, s.fg);
        let start = left + aw + pad;
        let area = Area::new(start, a.y, right - aw - pad - start, a.h);
        let color = if pending.is_some() && !s.focused {
            c.look.colors.selector
        } else {
            s.fg
        };
        c.text(Face::Text, value, area, color, Alignment::Center);
    } else {
        let aw = c.icon(|l| &mut l.icons.arrow, end, height, s.fg);
        let area = Area::new(left, a.y, right - aw - pad - left, a.h);
        c.text(Face::Text, value, area, s.fg, Alignment::Right);
    }
}

fn draw_info(c: &mut Canvas<'_>, item: &Item, range: Option<(f32, f32)>, value: &str, a: Area) {
    let colors = c.look.colors;
    let pad = c.look.pad;
    if item.caption.is_empty() {
        let area = Area::new(a.x + pad, a.y, a.w - 2.0 * pad, a.h);
        c.text(Face::Text, value, area, colors.text, Alignment::Left);
        return;
    }
    let label = item.caption.trim();
    let label = label.strip_suffix(':').unwrap_or(label);
    let area = Area::new(a.x + pad, a.y, a.w * 0.4, a.h);
    c.text(Face::Sub, label, area, colors.dim, Alignment::Left);
    if let Some((min, max)) = range {
        let v = first_number(value).unwrap_or(0.0);
        let fraction = if max > min {
            ((v - min) / (max - min)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (w, h) = (a.w * 0.45, 0.2 * c.look.unit);
        let bar = Area::new(a.x + a.w - w - pad, a.y + (a.h - h) / 2.0, w, h);
        c.bar(bar, fraction);
    } else {
        let area = Area::new(a.x + a.w * 0.4, a.y, a.w * 0.6 - pad, a.h);
        c.text(Face::Text, value, area, colors.text, Alignment::Right);
    }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn draw_graph(c: &mut Canvas<'_>, item: &Item, g: &Graph, detail: &str, a: Area) {
    let colors = c.look.colors;
    let (pad, head) = (c.look.pad, c.look.row);
    let last = g.history.back().copied();
    let warns = |v: f32| g.warn.is_some_and(|limit| v >= limit);

    let label = Area::new(a.x + pad, a.y, a.w * 0.4, head);
    c.text(
        Face::Text,
        &item.caption,
        label,
        colors.text,
        Alignment::Left,
    );
    c.write(format_args!("100{}", g.unit));
    let vw = c.width_of(Face::Text, c.scratch);
    match last {
        Some(v) => c.write(format_args!("{}{}", v.round() as i32, g.unit)),
        None => c.write(format_args!("-")),
    }
    let color = if last.is_some_and(warns) {
        WARNING
    } else {
        colors.title
    };
    let value = Area::new(a.x + a.w - pad - vw, a.y, vw, head);
    c.written(Face::Text, value, color, Alignment::Right);
    let width = a.w * 0.6 - 2.0 * pad - vw;
    let area = Area::new(a.x + a.w * 0.4, a.y, width, head);
    c.text(Face::Sub, detail, area, colors.dim, Alignment::Right);

    let (x, y) = (a.x + pad, a.y + head);
    let (w, h) = (a.w - 2.0 * pad, a.h - head - 0.3 * c.look.unit);
    c.rect(Area::new(x, y, w, h), colors.track);
    for line in [0.25, 0.5, 0.75] {
        c.rect(
            Area::new(x, (y + h * line).round(), w, 1.0),
            colors.separator,
        );
    }
    let top = g.max.unwrap_or_else(|| {
        let values = g.history.iter().map(|v| v * 1.2);
        values.fold(g.min + 1.0, f32::max)
    });
    let range = if top > g.min { top - g.min } else { 100.0 };
    let slot = w / g.length.max(1) as f32;
    let bar = (slot - (slot * 0.2).max(1.0)).max(1.0);
    for (k, &v) in g.history.iter().rev().enumerate() {
        let bh = (((v - g.min) / range).clamp(0.0, 1.0) * h).max(1.0);
        let area = Area::new(x + w - (k + 1) as f32 * slot, y + h - bh, bar, bh);
        let (from, to) = if warns(v) {
            (WARNING, WARNING)
        } else {
            (colors.selector, colors.selector_end)
        };
        c.gradient(area, from, with_alpha(to, 0x60), false);
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn draw_qr(c: &mut Canvas<'_>, qr: &Qr, wanted: f32, a: Area, logo: Option<&mut ImageComponent>) {
    if qr.modules.size == 0 {
        return;
    }
    let side = qr.side * (a.h / wanted).min(a.w / qr.side).min(1.0);
    let (border, logo_h, text_h) = qr.card.as_ref().map_or((0.0, 0.0, 0.0), |card| {
        (
            side * 0.05,
            if logo.is_some() { side / 4.0 } else { 0.0 },
            if card.text.is_empty() {
                0.0
            } else {
                side / 6.0
            },
        )
    });
    let (w, h) = (side + 2.0 * border, side + 2.0 * border + logo_h + text_h);
    let (x, y) = (a.x + (a.w - w) / 2.0, a.y + (a.h - h) / 2.0);
    if qr.card.is_some() {
        c.round(Area::new(x, y, w, h), w / 14.0, 0x0000_00FF);
    }
    if let Some(logo) = logo {
        fit(logo, side, logo_h * 0.9);
        let drawn = logo.get_size();
        let top = y + border + (logo_h - drawn.y) / 2.0;
        logo.set_position(x + (w - drawn.x) / 2.0, top, 0.0);
        logo.render(&c.trans);
    }
    let channel = |shift: u32| (qr.background >> shift & 0xFF) as f32;
    let light = 0.2126 * channel(24) + 0.7152 * channel(16) + 0.0722 * channel(8);
    let dark = if light < 128.0 {
        0xFFFF_FFFF
    } else {
        0x0000_00FF
    };
    let (qx, qy) = (x + border, y + border + logo_h);
    let module = side / qr.modules.size as f32;
    c.rect(Area::new(qx, qy, side, side), qr.background);
    for (row, cells) in qr.modules.rows().enumerate() {
        let mut col = 0;
        // one rectangle per run of dark squares
        for run in cells.chunk_by(|a, b| a == b) {
            if run[0] {
                let area = Area::new(
                    (qx + col as f32 * module).floor(),
                    (qy + row as f32 * module).floor(),
                    (run.len() as f32 * module).ceil(),
                    module.ceil(),
                );
                c.rect(area, dark);
            }
            col += run.len();
        }
    }
    if let Some(card) = qr.card.as_ref().filter(|_| text_h > 0.0) {
        let path = if card.font.is_empty() {
            c.look.fonts.text.get_path()
        } else {
            &card.font
        };
        let font = Font::get(((text_h * 0.6) as i32).max(8), path);
        let tw = font.size_text(&card.text, 1.0).x + text_h * 0.6;
        let (ty, th) = (qy + side + border * 0.5, text_h * 0.85);
        let pill = Area::new(x + (w - tw) / 2.0, ty, tw, th);
        c.round(pill, text_h * 0.3, 0x0000_64FF);
        let area = Area::new(x, ty, w, th);
        let trans = c.trans;
        c.texts.draw(
            &font,
            &card.text,
            area,
            0x9696_C8FF,
            Alignment::Center,
            &trans,
        );
    }
}

/// The cover, with the bars over it.
#[allow(clippy::cast_precision_loss)]
fn draw_cover(
    c: &mut Canvas<'_>,
    p: &Player,
    bars: bool,
    art: Area,
    picture: Option<&mut WebImageComponent>,
) {
    let colors = c.look.colors;
    let mut picture = picture.filter(|_| !p.track.cover.is_empty());
    let has_cover = picture.as_mut().is_some_and(|i| i.image_mut().has_image());
    if !has_cover {
        // until the cover is there
        c.rect(art, colors.track);
        let selector = |alpha| with_alpha(colors.selector, alpha);
        c.gradient(art, selector(0x66), selector(0), true);
        if !bars {
            c.text(Face::PlayerIcons, NOTE, art, colors.dim, Alignment::Center);
        }
    }
    if let Some(picture) = picture {
        c.picture(picture, art);
        if bars && has_cover {
            // the bars show on a light cover too
            let size = picture.get_size();
            let x = art.x + (art.w - size.x) / 2.0;
            let half = Area::new(x, art.y + art.h / 2.0, size.x, size.y / 2.0);
            c.gradient(half, 0, 0x0000_008C, true);
        }
    }
    if bars {
        let (w, gap) = (0.085 * art.w, 0.05 * art.w);
        let n = BANDS as f32;
        let x = art.x + (art.w - n * w - (n - 1.0) * gap) / 2.0;
        let base = art.y + 0.88 * art.h;
        for (i, band) in p.bands.iter().enumerate() {
            let h = art.h * (0.05 + 0.42 * p.bars * band);
            let area = Area::new(x + i as f32 * (w + gap), base - h, w, h);
            c.round(area, w.min(h) / 2.0, with_alpha(colors.selector, 0xE6));
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn draw_player(
    c: &mut Canvas<'_>,
    p: &Player,
    bars: bool,
    rect: Rect,
    s: State,
    picture: Option<&mut WebImageComponent>,
) {
    let colors = c.look.colors;
    let pad = c.look.pad;
    let side = rect.h as f32 - 2.0 * pad;
    let art = Area::new(rect.x as f32 + pad, rect.y as f32 + pad, side, side);
    draw_cover(c, p, bars, art, picture);

    let track = &p.track;
    let x = art.x + side + 2.0 * pad;
    let w = (rect.x + rect.w) as f32 - pad - x;
    let line = c.look.fonts.sub.get_height(1.3);
    let title_h = c.look.fonts.player.get_height(1.15);
    let artist_h = c.look.fonts.text.get_height(1.2);
    let mut y = art.y;
    let area = Area::new(x, y, w, line);
    c.text(Face::Sub, &track.source, area, colors.dim, Alignment::Left);
    y += line;
    let title = if track.title.is_empty() {
        tr("Nothing playing")
    } else {
        &track.title
    };
    let area = Area::new(x, y, w, title_h);
    c.text(Face::Player, title, area, colors.text, Alignment::Left);
    y += title_h;
    let area = Area::new(x, y, w, artist_h);
    c.text(Face::Text, &track.artist, area, colors.dim, Alignment::Left);
    y += c.look.fonts.text.get_height(1.3);

    if track.live {
        c.write(format_args!("{LIVE}{}", tr("LIVE")));
        let area = Area::new(x, y, w, line);
        c.written(Face::Sub, area, colors.text, Alignment::Left);
    } else if track.duration > 0 {
        let time = c.width_of(Face::Sub, "00:00") + pad;
        let (bw, bh) = (w - 2.0 * time, 0.2 * c.look.unit);
        let fraction = (track.position as f32 / track.duration as f32).clamp(0.0, 1.0);
        let (minutes, seconds) = clock(track.position);
        c.write(format_args!("{minutes}:{seconds:02}"));
        c.written(
            Face::Sub,
            Area::new(x, y, time, line),
            colors.dim,
            Alignment::Left,
        );
        c.bar(Area::new(x + time, y + (line - bh) / 2.0, bw, bh), fraction);
        let (minutes, seconds) = clock(track.duration);
        c.write(format_args!("{minutes}:{seconds:02}"));
        let area = Area::new(x + time + bw, y, time, line);
        c.written(Face::Sub, area, colors.dim, Alignment::Right);
    }

    let glyphs = [PREVIOUS, if track.playing { PAUSE } else { PLAY }, NEXT];
    let buttons = player_buttons(c.look, rect);
    for (i, (r, glyph)) in buttons.into_iter().zip(glyphs).enumerate() {
        let (selected, main) = (s.focused && p.button == i, i == 1);
        let (disc, color) = if selected {
            (colors.selector, colors.selected)
        } else if main {
            (colors.text, colors.background)
        } else {
            (colors.track, colors.text)
        };
        let area = Area::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        c.round(area, area.w / 2.0, disc);
        let face = if main { Face::PlayerIcons } else { Face::Icons };
        c.text(face, glyph, area, color, Alignment::Center);
    }
}
