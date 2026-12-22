//! What the control center shows: the controls described by Batocera's
//! `controlcenter.xml`, their values and their conditions, without their
//! places on the screen (`super::card`).
//!
//! ```text
//! <features>
//!   <vgroup role="header|footer">   the lines under the title and at the end
//!   <feature> <tab display target if/> ...   the tabs
//!   <hgroup name="...">             the panel of the tab with that target
//!     <feature display="label">     one row; its elements make the controls:
//!       button + progressbar + button        a slider
//!       switch / toggle                      ON / OFF
//!       choice, choice_cmd (+ text)          a list, the text its value
//!       button, button_confirm, doc          a button
//!       text, progressbar                    a line of information
//!       graph (+ text), img, qrcode, gallery, player
//! ```
//!
//! A text may hold commands (`super::shell`); each such text is a
//! [`Binding`], read again every `refresh` seconds while its tab shows.
//! `if` shows an element while its text is not empty (`!`: while it is),
//! or while the element of an id is shown (`id(name)`).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use qrcodegen::{QrCode, QrCodeEcc};

use super::shell::has_commands;
use super::spectrum::BANDS;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::core::utils::c_num::strtod;
use crate::core::utils::pugixml::{XmlAttribute, XmlDocument, XmlNode, as_float};
use crate::core::utils::string_util;

/// The names an item had stay unused after it is gone: a command that
/// ends later finds nothing.
pub type ItemId = u32;
/// An index in [`Model::bindings`].
pub type BindingId = usize;

/// How long the answer of a command is used by the texts holding it.
const TTL: Duration = Duration::from_secs(1);
/// How long a value shown before its command applied it stays.
const PENDING_MS: i32 = 2000;

/// A text of the file and what it is now.
#[derive(Debug, Default)]
pub struct Binding {
    pub template: String,
    /// 0: read once.
    pub refresh_ms: i32,
    pub ttl: Duration,
    /// The tab it is read for; `None`: always.
    pub tab: Option<usize>,
    pub value: String,
    /// Read at least once.
    pub resolved: bool,
    /// Asked, not answered yet.
    pub inflight: bool,
    /// The answer to come was asked before a change: asked again.
    pub stale: bool,
    pub elapsed_ms: i32,
    /// A value the user just chose shows; answers are ignored meanwhile.
    pub hold_ms: i32,
    /// The item whose content the value is.
    pub owner: Option<ItemId>,
}

impl Binding {
    /// Neither empty nor unknown.
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.resolved && !self.value.trim().is_empty()
    }

    /// Shows `value` before the command has applied it: an answer already
    /// on its way predates it and is dropped.
    pub fn show_pending(&mut self, value: &str) {
        value.clone_into(&mut self.value);
        self.hold_ms = PENDING_MS;
        self.stale |= self.inflight;
    }
}

/// `if`.
#[derive(Debug, Clone)]
pub struct Condition {
    negate: bool,
    on: Operand,
}

#[derive(Debug, Clone)]
enum Operand {
    Text(BindingId),
    /// `id(name)`.
    Shown(Rc<str>),
}

/// A command and what follows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Action {
    pub command: String,
    pub after: String,
    /// The ids of the elements read again.
    pub update: Vec<String>,
}

#[derive(Debug)]
pub struct Slider {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub unit: String,
    /// The names of the steps, from `min`, in place of the number.
    pub names: Vec<String>,
    pub decrease: String,
    pub increase: String,
    /// The command setting `{value}`.
    pub set: String,
    /// Where a finger holds it.
    pub target: f32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Press {
    Run {
        command: String,
        /// The question asked first (empty: the label's).
        confirm: Option<String>,
    },
    Toggle {
        on: String,
        off: String,
    },
    /// The value is a document to show.
    Open,
}

#[derive(Debug)]
pub struct Button {
    pub press: Press,
    /// The second line, in capitals.
    pub sub_caption: String,
    /// The picture above the two lines (a gallery's tile): a path or URL.
    pub picture: Option<String>,
    /// The document is being downloaded.
    pub loading: bool,
}

#[derive(Debug, Default)]
pub struct Cycler {
    pub choices: Vec<(String, Action)>,
    /// `choice_cmd`: the commands printing the names and the arguments,
    /// a line each, and the action the argument is added to.
    pub names: String,
    pub arguments: String,
    pub action: Action,
    pub ttl: Duration,
    /// The choice shown before it is applied.
    pub pending: Option<usize>,
    pub apply_in_ms: i32,
}

impl Cycler {
    /// The names are known without asking: left and right go through them.
    #[must_use]
    pub fn is_static(&self) -> bool {
        self.names.is_empty()
            && !self.choices.is_empty()
            && !self.choices.iter().any(|(name, _)| has_commands(name))
    }

    /// The choice named `value`.
    #[must_use]
    pub fn position(&self, value: &str) -> Option<usize> {
        let value = string_util::to_lower(value.trim());
        if value.is_empty() {
            return None;
        }
        self.choices
            .iter()
            .position(|(name, _)| string_util::to_lower(name) == value)
    }
}

#[derive(Debug)]
pub struct Graph {
    pub history: VecDeque<f32>,
    pub length: usize,
    pub min: f32,
    /// `None`: `auto`, 1.2 times the highest value.
    pub max: Option<f32>,
    pub unit: String,
    /// From this value on, in the warning color.
    pub warn: Option<f32>,
    /// The text on the right of the name.
    pub detail: Option<BindingId>,
}

impl Graph {
    pub fn push(&mut self, value: f32) {
        self.history.push_back(value);
        while self.history.len() > self.length {
            self.history.pop_front();
        }
    }
}

/// A QR code's squares, row by row.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Modules {
    pub size: usize,
    dark: Vec<bool>,
}

impl Modules {
    #[must_use]
    pub fn encode(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::default();
        }
        match QrCode::encode_text(text, QrCodeEcc::Low) {
            Ok(code) => {
                let n = code.size();
                Self {
                    size: usize::try_from(n).unwrap_or(0),
                    dark: (0..n)
                        .flat_map(|y| (0..n).map(move |x| (x, y)))
                        .map(|(x, y)| code.get_module(x, y))
                        .collect(),
                }
            }
            Err(e) => {
                log::warn!("ControlCenter: qrcode not generated: {e}");
                Self::default()
            }
        }
    }

    pub fn rows(&self) -> impl Iterator<Item = &[bool]> {
        self.dark.chunks(self.size.max(1))
    }
}

#[derive(Debug)]
pub struct Qr {
    /// The side of the code, in pixels.
    pub side: f32,
    pub background: u32,
    /// `style="card"`: on a rounded card, with a picture above and a text
    /// below.
    pub card: Option<QrCard>,
    pub modules: Modules,
}

#[derive(Debug, Default)]
pub struct QrCard {
    pub logo: String,
    pub text: String,
    pub font: String,
}

/// The music playing, as `/music` tells it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Track {
    /// The source and what it plays, in capitals.
    pub source: String,
    pub title: String,
    /// The artist and the album.
    pub artist: String,
    pub cover: String,
    pub playing: bool,
    pub live: bool,
    pub position: i32,
    pub duration: i32,
}

const SEPARATOR: &str = "  ·  ";

impl Track {
    /// `None` when `json` is not a track.
    #[must_use]
    pub fn parse(json: &str) -> Option<Self> {
        let doc = Document::parse(json.as_bytes());
        let root = doc.root();
        if !root.is_object() {
            return None;
        }
        let text = |key| root.string_member(key).unwrap_or_default();
        let flag = |key| matches!(root.get(key), Value::True);
        #[allow(clippy::cast_possible_truncation)]
        let number = |key| match root.get(key) {
            Value::Int(i) => *i,
            Value::Number(n) => *n as i32,
            _ => 0,
        };
        let join = |a: String, b: String| match (a.is_empty(), b.is_empty()) {
            (_, true) => a,
            (true, false) => b,
            (false, false) => a + SEPARATOR + &b,
        };
        Some(Self {
            source: string_util::to_upper(&join(text("sourceName"), text("context"))),
            title: text("title"),
            artist: join(text("artist"), text("album")),
            cover: text("cover"),
            playing: flag("playing"),
            live: flag("live"),
            position: number("position"),
            duration: number("duration"),
        })
    }
}

/// The buttons of a player.
pub const PLAYER_BUTTONS: usize = 3;

#[derive(Debug, Default)]
pub struct Player {
    pub track: Track,
    /// Previous, play or pause, next.
    pub commands: [String; PLAYER_BUTTONS],
    /// The selected button.
    pub button: usize,
    /// Empty: no bars.
    pub visualiser: Option<BindingId>,
    /// The bars' heights, and how much of them shows.
    pub bands: [f32; BANDS],
    pub bars: f32,
    pub bars_ms: i32,
}

#[derive(Debug)]
pub enum Kind {
    Slider(Slider),
    Button(Button),
    Cycler(Cycler),
    /// A name and its value; with a range, as a bar.
    Info(Option<(f32, f32)>),
    /// The height, as a fraction of the output's.
    Image(f32),
    Qr(Qr),
    Graph(Graph),
    Player(Player),
    /// Its value lists the buttons following it.
    Gallery {
        action: Action,
        confirm: Option<String>,
        tiles: Vec<ItemId>,
    },
}

#[derive(Debug)]
pub struct Item {
    pub kind: Kind,
    pub label: String,
    /// The label in capitals, as drawn.
    pub caption: String,
    pub value: Option<BindingId>,
    pub conditions: Vec<Condition>,
    /// Empty: shown, but not usable.
    pub enabled: Option<BindingId>,
    /// What it then says.
    pub disabled_caption: String,
    pub after: String,
    pub update: Vec<String>,
    /// The commands running for it.
    pub running: u32,
    /// The text of a button of the header or the footer, in capitals.
    pub chip: String,
}

impl Item {
    fn set_label(&mut self, label: &str) {
        label.clone_into(&mut self.label);
        self.caption = string_util::to_upper(label);
    }

    /// The action `command`, followed by what the element says.
    #[must_use]
    pub fn action(&self, command: &str) -> Action {
        Action {
            command: command.to_owned(),
            after: self.after.clone(),
            update: self.update.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Tab {
    /// In capitals.
    pub caption: String,
    target: String,
    conditions: Vec<Condition>,
    pub items: Vec<ItemId>,
}

/// What the file describes.
#[derive(Debug, Default)]
pub struct Model {
    pub bindings: Vec<Binding>,
    pub items: BTreeMap<ItemId, Item>,
    pub tabs: Vec<Tab>,
    pub header: Vec<ItemId>,
    pub footer: Vec<ItemId>,
    ids: HashMap<String, ItemId>,
    next_id: ItemId,
}

/// Whether a switch's value is on.
#[must_use]
pub fn is_on(value: &str) -> bool {
    let v = value.trim();
    ["1", "true", "on", "yes", "enabled"]
        .iter()
        .any(|on| v.eq_ignore_ascii_case(on))
}

/// The first number in `text` (`"-5 dB"`, `"CPU 12.5%"`).
#[must_use]
pub fn first_number(text: &str) -> Option<f32> {
    let b = text.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let start = (0..b.len()).find(|&i| digit(i) || (b[i] == b'-' && digit(i + 1)))?;
    #[allow(clippy::cast_possible_truncation)]
    Some(strtod(&text[start..]).value as f32)
}

/// The last number in `text`, when it is one a step can be.
fn last_number(text: &str) -> Option<f32> {
    let b = text.as_bytes();
    let start = (0..b.len())
        .rev()
        .find(|&i| b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_digit()))?;
    #[allow(clippy::cast_possible_truncation)]
    let n = strtod(&text[start..]).value as f32;
    (n > 0.0).then_some(n)
}

/// `"Vol -"` and `"Vol +"` are for `"Vol"`.
fn common_label(a: &str, b: &str) -> String {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b);
    same.map(|(c, _)| c).collect::<String>().trim().to_owned()
}

/// The ids of `updateids`.
fn split_ids(ids: &str) -> Vec<String> {
    ids.split([' ', ',', ';'])
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect()
}

fn attribute<'a>(node: XmlNode<'a>, name: &str) -> &'a str {
    node.attribute(name).map_or("", |a| a.value())
}

fn number(node: XmlNode<'_>, name: &str, default: f32) -> f32 {
    node.attribute(name)
        .map_or(default, |a| as_float(a.value()))
}

/// `refresh`, in seconds.
fn refresh(node: XmlNode<'_>) -> f32 {
    number(node, "refresh", 0.0)
}

/// A size: a percentage of the output's height, or pixels.
fn dimension(text: &str, output_height: f32) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    let n = strtod(text).value as f32;
    if text.ends_with('%') {
        n / 100.0 * output_height
    } else {
        n
    }
}

/// `#rrggbb`, opaque.
fn color(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?.get(..6)?;
    u32::from_str_radix(digits, 16).ok().map(|c| c << 8 | 0xFF)
}

/// Where the elements built go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Header,
    Footer,
    Tab(usize),
}

impl Place {
    fn tab(self) -> Option<usize> {
        match self {
            Self::Tab(i) => Some(i),
            Self::Header | Self::Footer => None,
        }
    }
}

/// Reads the file into a [`Model`].
struct Builder<'a> {
    model: Model,
    translate: &'a dyn Fn(&str) -> String,
    output_height: f32,
}

/// The elements of one row, by what they are.
#[derive(Default)]
struct Row<'x> {
    buttons: Vec<XmlNode<'x>>,
    progress: Vec<XmlNode<'x>>,
    texts: VecDeque<XmlNode<'x>>,
    switches: Vec<XmlNode<'x>>,
    choices: Vec<XmlNode<'x>>,
    images: Vec<XmlNode<'x>>,
    codes: Vec<XmlNode<'x>>,
    documents: Vec<XmlNode<'x>>,
    graphs: Vec<XmlNode<'x>>,
    galleries: Vec<XmlNode<'x>>,
    players: Vec<XmlNode<'x>>,
}

impl<'x> Row<'x> {
    fn sort(nodes: &[XmlNode<'x>]) -> Self {
        let mut row = Self::default();
        for &n in nodes {
            match n.name() {
                "button" | "button_confirm" => row.buttons.push(n),
                "progressbar" => row.progress.push(n),
                "text" => row.texts.push_back(n),
                "switch" | "toggle" => row.switches.push(n),
                "choice" | "choice_cmd" => row.choices.push(n),
                "img" => row.images.push(n),
                "qrcode" => row.codes.push(n),
                "doc" => row.documents.push(n),
                "graph" => row.graphs.push(n),
                "gallery" => row.galleries.push(n),
                "player" => row.players.push(n),
                other => log::debug!("ControlCenter: <{other}> is not known"),
            }
        }
        row
    }
}

/// The row an element is built for.
#[derive(Clone, Copy)]
struct Context<'c> {
    place: Place,
    conditions: &'c [Condition],
}

impl<'x> Builder<'_> {
    /// A text of the file in the user's language (never a command).
    fn tr(&self, text: &str) -> String {
        if text.is_empty() || has_commands(text) {
            return text.to_owned();
        }
        (self.translate)(text)
    }

    fn tr_attribute(&self, node: XmlNode<'_>, name: &str) -> String {
        self.tr(attribute(node, name))
    }

    fn bind(&mut self, template: &str, refresh: f32, tab: Option<usize>) -> BindingId {
        #[allow(clippy::cast_possible_truncation)]
        let refresh_ms = (refresh * 1000.0) as i32;
        let fixed = !has_commands(template);
        self.model.bindings.push(Binding {
            template: template.to_owned(),
            refresh_ms,
            ttl: if refresh_ms > 0 {
                TTL.min(Duration::from_millis(refresh_ms.unsigned_abs().into()) / 2)
            } else {
                TTL
            },
            tab,
            value: if fixed {
                template.to_owned()
            } else {
                String::new()
            },
            resolved: fixed,
            ..Binding::default()
        });
        self.model.bindings.len() - 1
    }

    fn condition(
        &mut self,
        node: XmlNode<'_>,
        refresh: f32,
        tab: Option<usize>,
    ) -> Option<Condition> {
        let text = attribute(node, "if").trim();
        if text.is_empty() {
            return None;
        }
        let (negate, text) = match text.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let id = text.strip_prefix("id(").and_then(|t| t.strip_suffix(')'));
        let on = match id {
            Some(id) => Operand::Shown(id.into()),
            None => Operand::Text(self.bind(text, refresh, tab)),
        };
        Some(Condition { negate, on })
    }

    fn name(&mut self, node: XmlNode<'_>, item: ItemId) {
        let id = attribute(node, "id");
        if !id.is_empty() {
            self.model.ids.insert(id.to_owned(), item);
        }
    }

    fn add(&mut self, context: Context<'_>, node: XmlNode<'x>, kind: Kind) -> ItemId {
        let tab = context.place.tab();
        let mut conditions = context.conditions.to_vec();
        conditions.extend(self.condition(node, refresh(node), tab));
        let enabled = attribute(node, "enabled");
        let enabled =
            (!enabled.is_empty()).then(|| self.bind(enabled, refresh(node).max(2.0), tab));
        let disabled = self.tr_attribute(node, "disabled_display");
        let id = self.model.insert(Item {
            kind,
            label: String::new(),
            caption: String::new(),
            value: None,
            conditions,
            enabled,
            disabled_caption: string_util::to_upper(&disabled),
            after: attribute(node, "afterclick").to_owned(),
            update: split_ids(attribute(node, "updateids")),
            running: 0,
            chip: String::new(),
        });
        self.name(node, id);
        let list = match context.place {
            Place::Header => &mut self.model.header,
            Place::Footer => &mut self.model.footer,
            Place::Tab(i) => &mut self.model.tabs[i].items,
        };
        list.push(id);
        id
    }

    fn label(&mut self, id: ItemId, label: &str) {
        if let Some(item) = self.model.items.get_mut(&id) {
            item.set_label(label);
        }
    }

    /// Makes `template` the content of `id`, and applies it when it is
    /// already known.
    fn value(&mut self, id: ItemId, template: &str, refresh: f32, tab: Option<usize>) {
        let binding = self.bind(template, refresh, tab);
        self.model.bindings[binding].owner = Some(id);
        if let Some(item) = self.model.items.get_mut(&id) {
            item.value = Some(binding);
        }
        if self.model.bindings[binding].resolved {
            self.model.apply_value(id);
        }
    }

    fn container(&mut self, node: XmlNode<'x>, place: Place, mut conditions: Vec<Condition>) {
        conditions.extend(self.condition(node, refresh(node), place.tab()));
        if node.name() == "feature" {
            let nodes: Vec<_> = node.children().filter(|n| n.is_element()).collect();
            let label = self.tr_attribute(node, "display");
            self.row(&label, &nodes, place, &conditions);
            return;
        }
        // the elements between two features make a row
        let mut nodes = Vec::new();
        for child in node.children().filter(|n| n.is_element()) {
            if matches!(child.name(), "feature" | "hgroup" | "vgroup") {
                self.row("", &std::mem::take(&mut nodes), place, &conditions);
                self.container(child, place, conditions.clone());
            } else {
                nodes.push(child);
            }
        }
        self.row("", &nodes, place, &conditions);
    }

    /// The controls of one row named `label`: the first one of them that
    /// shows a name takes it.
    fn row(&mut self, label: &str, nodes: &[XmlNode<'x>], place: Place, conditions: &[Condition]) {
        let mut row = Row::sort(nodes);
        let at = Context { place, conditions };
        let mut free_label = label;
        if place.tab().is_some() && row.progress.len() == 1 && row.buttons.len() >= 2 {
            let (minus, plus) = (row.buttons.remove(0), row.buttons.pop());
            if let (Some(plus), Some(bar)) = (plus, row.progress.pop()) {
                self.slider(at, label, minus, bar, plus);
                free_label = "";
            }
        }
        for node in std::mem::take(&mut row.switches) {
            self.switch(at, label, node);
            free_label = "";
        }
        if !row.choices.is_empty() {
            self.cycler(at, label, &mut row);
            free_label = "";
        }
        let alone = row.buttons.len() == 1;
        for node in row.buttons {
            self.button(at, label, free_label, alone, node);
            free_label = "";
        }
        for node in row.graphs {
            let detail = row.texts.pop_front();
            self.graph(at, label, node, detail);
            free_label = "";
        }
        for node in row.documents {
            self.document(at, node);
            free_label = "";
        }
        for node in row.texts {
            let text = self.tr_attribute(node, "display");
            self.info(at, std::mem::take(&mut free_label), node, &text, None);
        }
        for node in row.progress {
            let range = (number(node, "min", 0.0), number(node, "max", 100.0));
            let text = attribute(node, "display");
            self.info(at, std::mem::take(&mut free_label), node, text, Some(range));
        }
        for node in row.codes {
            self.code(at, node);
        }
        for node in row.images {
            self.image(at, node);
        }
        for node in row.players {
            self.player(at, node);
        }
        for node in row.galleries {
            self.gallery(at, node);
        }
    }

    fn slider(
        &mut self,
        at: Context<'_>,
        label: &str,
        minus: XmlNode<'x>,
        bar: XmlNode<'x>,
        plus: XmlNode<'x>,
    ) {
        let increase = attribute(plus, "action").to_owned();
        let names = attribute(bar, "labels").split('|');
        let slider = Slider {
            min: number(bar, "min", 0.0),
            max: number(bar, "max", 100.0),
            step: last_number(&increase).unwrap_or(5.0),
            unit: bar.attribute("unit").map_or("%", |a| a.value()).to_owned(),
            names: names
                .filter(|n| !n.is_empty())
                .map(|n| self.tr(n))
                .collect(),
            decrease: attribute(minus, "action").to_owned(),
            increase,
            set: attribute(bar, "action_set").to_owned(),
            target: 0.0,
        };
        let id = self.add(at, bar, Kind::Slider(slider));
        if label.is_empty() {
            let common = common_label(
                &self.tr_attribute(minus, "display"),
                &self.tr_attribute(plus, "display"),
            );
            self.label(id, &common);
        } else {
            self.label(id, label);
        }
        self.value(id, attribute(bar, "display"), refresh(bar), at.place.tab());
        self.name(minus, id);
        self.name(plus, id);
    }

    fn switch(&mut self, at: Context<'_>, label: &str, node: XmlNode<'x>) {
        let press = Press::Toggle {
            on: attribute(node, "action_on").to_owned(),
            off: attribute(node, "action_off").to_owned(),
        };
        let id = self.add(at, node, Kind::Button(Button::new(press)));
        if label.is_empty() {
            let own = self.tr_attribute(node, "display");
            self.label(id, &own);
        } else {
            self.label(id, label);
        }
        self.value(id, attribute(node, "value"), refresh(node), at.place.tab());
    }

    fn cycler(&mut self, at: Context<'_>, label: &str, row: &mut Row<'x>) {
        let mut cycler = Cycler {
            ttl: Duration::from_secs(5),
            ..Cycler::default()
        };
        for &node in &row.choices {
            let cache = Duration::try_from_secs_f32(number(node, "cache", 5.0));
            cycler.ttl = cycler.ttl.max(cache.unwrap_or_default());
            let action = Action {
                command: attribute(node, "action").to_owned(),
                after: attribute(node, "afterclick").to_owned(),
                update: split_ids(attribute(node, "updateids")),
            };
            if node.name() == "choice_cmd" {
                attribute(node, "display").clone_into(&mut cycler.names);
                attribute(node, "action_arg").clone_into(&mut cycler.arguments);
                cycler.action = action;
            } else {
                cycler
                    .choices
                    .push((self.tr_attribute(node, "display"), action));
            }
        }
        let id = self.add(at, row.choices[0], Kind::Cycler(cycler));
        match row.buttons.first() {
            Some(&button) if label.is_empty() => {
                let own = self.tr_attribute(button, "display");
                self.label(id, &own);
            }
            _ => self.label(id, label),
        }
        if let Some(text) = row.texts.pop_front() {
            let display = self.tr_attribute(text, "display");
            self.value(id, &display, refresh(text), at.place.tab());
            self.name(text, id);
        }
    }

    fn button(
        &mut self,
        at: Context<'_>,
        row_label: &str,
        free_label: &str,
        alone: bool,
        node: XmlNode<'x>,
    ) {
        let display = self.tr_attribute(node, "display");
        let confirm = node.name() == "button_confirm";
        let mut button = Button::new(Press::Run {
            command: attribute(node, "action").to_owned(),
            confirm: confirm.then(String::new),
        });
        let names_action = alone && !free_label.is_empty() && free_label != display;
        if names_action {
            button.sub_caption = string_util::to_upper(&display);
        }
        let id = self.add(at, node, Kind::Button(button));
        self.label(id, if names_action { free_label } else { &display });
        if at.place.tab().is_none()
            && let Some(item) = self.model.items.get_mut(&id)
        {
            // the row names the action, the button often only says "Toggle"
            let text = if alone && !row_label.is_empty() {
                row_label
            } else {
                &display
            };
            item.chip = string_util::to_upper(text);
        }
    }

    fn document(&mut self, at: Context<'_>, node: XmlNode<'x>) {
        let label = node.attribute("display").map_or("View", |a| a.value());
        let label = self.tr(label);
        let id = self.add(at, node, Kind::Button(Button::new(Press::Open)));
        self.label(id, &label);
        if at.place.tab().is_none()
            && let Some(item) = self.model.items.get_mut(&id)
        {
            item.chip = item.caption.clone();
        }
        self.value(
            id,
            attribute(node, "content"),
            refresh(node),
            at.place.tab(),
        );
    }

    fn graph(
        &mut self,
        at: Context<'_>,
        label: &str,
        node: XmlNode<'x>,
        detail: Option<XmlNode<'x>>,
    ) {
        let tab = at.place.tab();
        let unit = node.attribute("unit").map_or("%", |a| a.value());
        let warn = match node.attribute("warn") {
            Some(a) => Some(as_float(a.value())).filter(|&w| w >= 0.0),
            None => (unit == "%").then_some(85.0),
        };
        let length = node.attribute("history").map_or(60, XmlAttribute::as_int);
        let detail_text = detail.map(|d| {
            let text = self.tr_attribute(d, "display");
            self.bind(&text, refresh(d), tab)
        });
        let graph = Graph {
            history: VecDeque::new(),
            length: usize::try_from(length).unwrap_or(0).clamp(2, 1000),
            min: number(node, "min", 0.0),
            max: (attribute(node, "max") != "auto").then(|| number(node, "max", 100.0)),
            unit: unit.to_owned(),
            warn,
            detail: detail_text,
        };
        let id = self.add(at, node, Kind::Graph(graph));
        self.label(id, label);
        let every = refresh(node);
        let every = if every > 0.0 { every } else { 1.0 };
        self.value(id, attribute(node, "display"), every, tab);
        if let Some(detail) = detail {
            self.name(detail, id);
        }
    }

    fn info(
        &mut self,
        at: Context<'_>,
        label: &str,
        node: XmlNode<'x>,
        text: &str,
        range: Option<(f32, f32)>,
    ) {
        let id = self.add(at, node, Kind::Info(range));
        self.label(id, label);
        if at.place.tab().is_some()
            && let Some(item) = self.model.items.get_mut(&id)
        {
            let name = item.caption.trim();
            item.caption = name.strip_suffix(':').unwrap_or(name).to_owned();
        }
        self.value(id, text, refresh(node), at.place.tab());
    }

    fn code(&mut self, at: Context<'_>, node: XmlNode<'x>) {
        let given = |name| dimension(attribute(node, name), self.output_height);
        let side = [given("width"), given("height"), 160.0]
            .into_iter()
            .find(|&s| s > 0.0)
            .unwrap_or(160.0);
        let card = (attribute(node, "style") == "card").then(|| QrCard {
            logo: attribute(node, "logo").to_owned(),
            text: attribute(node, "text").to_owned(),
            font: attribute(node, "font").to_owned(),
        });
        let qr = Qr {
            side,
            background: color(attribute(node, "bg")).unwrap_or(0xFFFF_FFFF),
            card,
            modules: Modules::default(),
        };
        let id = self.add(at, node, Kind::Qr(qr));
        self.value(
            id,
            attribute(node, "display"),
            refresh(node),
            at.place.tab(),
        );
    }

    fn image(&mut self, at: Context<'_>, node: XmlNode<'x>) {
        let text = attribute(node, "height");
        let height = if at.place.tab().is_none() {
            0.03
        } else if text.is_empty() {
            0.15
        } else {
            dimension(text, self.output_height) / self.output_height
        };
        let id = self.add(at, node, Kind::Image(height));
        self.value(
            id,
            attribute(node, "display"),
            refresh(node),
            at.place.tab(),
        );
    }

    fn player(&mut self, at: Context<'_>, node: XmlNode<'x>) {
        let tab = at.place.tab();
        let visualiser = node.attribute("visualiser");
        let visualiser = visualiser.map(|a| self.bind(a.value(), 0.0, tab));
        let player = Player {
            commands: ["action_previous", "action_toggle", "action_next"]
                .map(|name| attribute(node, name).to_owned()),
            button: 1,
            visualiser,
            ..Player::default()
        };
        let id = self.add(at, node, Kind::Player(player));
        let every = refresh(node);
        let every = if every > 0.0 { every } else { 1.0 };
        self.value(id, attribute(node, "display"), every, tab);
    }

    fn gallery(&mut self, at: Context<'_>, node: XmlNode<'x>) {
        let confirm = self.tr_attribute(node, "confirm");
        let kind = Kind::Gallery {
            action: Action {
                command: attribute(node, "action").to_owned(),
                after: attribute(node, "afterclick").to_owned(),
                update: split_ids(attribute(node, "updateids")),
            },
            confirm: Some(confirm).filter(|c| !c.is_empty()),
            tiles: Vec::new(),
        };
        let id = self.add(at, node, kind);
        self.value(
            id,
            attribute(node, "display"),
            refresh(node),
            at.place.tab(),
        );
    }

    fn features(&mut self, root: XmlNode<'x>) {
        // (sorted by name, as the panels of a file without tabs are shown)
        let mut panels = BTreeMap::new();
        let mut loose = Vec::new();
        for node in root.children().filter(|n| n.is_element()) {
            match (node.name(), attribute(node, "role")) {
                ("vgroup", "header") => self.container(node, Place::Header, Vec::new()),
                ("vgroup", "footer") => self.container(node, Place::Footer, Vec::new()),
                ("feature", _) if node.child("tab").is_some() => {
                    for tab in node.children_named("tab") {
                        let condition = self.condition(tab, refresh(tab).max(3.0), None);
                        let caption = self.tr_attribute(tab, "display");
                        self.model.tabs.push(Tab {
                            caption: string_util::to_upper(&caption),
                            target: attribute(tab, "target").to_owned(),
                            conditions: condition.into_iter().collect(),
                            items: Vec::new(),
                        });
                    }
                }
                ("hgroup", _) if node.attribute("name").is_some() => {
                    panels.insert(attribute(node, "name"), node);
                }
                _ => loose.push(node),
            }
        }
        if self.model.tabs.is_empty() {
            self.model.tabs.push(Tab::default());
            loose.extend(panels.values().copied());
        }
        for i in 0..self.model.tabs.len() {
            let target = &self.model.tabs[i].target;
            if target.is_empty() {
                for &node in &loose {
                    self.container(node, Place::Tab(i), Vec::new());
                }
            } else if let Some(&node) = panels.get(target.as_str()) {
                self.container(node, Place::Tab(i), Vec::new());
            }
        }
    }
}

impl Button {
    fn new(press: Press) -> Self {
        Self {
            press,
            sub_caption: String::new(),
            picture: None,
            loading: false,
        }
    }
}

/// What a new value changed, for the one drawing it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// The items shown, or their sizes.
    pub layout: bool,
    /// The item whose picture is another one.
    pub picture: Option<ItemId>,
    /// The items replaced by others (a gallery's).
    pub removed: Vec<ItemId>,
    /// A graph has one more value.
    pub history: bool,
}

impl Model {
    /// Reads the file at `path`, its texts through `translate`, for an
    /// output `output_height` pixels high.
    ///
    /// # Errors
    ///
    /// Why the file cannot be read.
    pub fn load(
        path: &str,
        translate: &dyn Fn(&str) -> String,
        output_height: f32,
    ) -> Result<Self, String> {
        let mut doc = XmlDocument::new();
        let result = doc.load_file(path);
        if !result.ok() {
            return Err(result.description().to_owned());
        }
        Ok(Self::from_document(&doc, translate, output_height))
    }

    fn from_document(
        doc: &XmlDocument,
        translate: &dyn Fn(&str) -> String,
        output_height: f32,
    ) -> Self {
        let mut builder = Builder {
            model: Self::default(),
            translate,
            output_height: output_height.max(1.0),
        };
        match doc.child("features") {
            Some(root) => builder.features(root),
            None => builder.model.tabs.push(Tab::default()),
        }
        builder.model
    }

    fn insert(&mut self, item: Item) -> ItemId {
        let id = self.next_id;
        self.next_id += 1;
        self.items.insert(id, item);
        id
    }

    /// The element `<... id="name">`.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<ItemId> {
        self.ids.get(name).copied()
    }

    /// The value of `item`, empty until it is known.
    #[must_use]
    pub fn text(&self, item: &Item) -> &str {
        item.value.map_or("", |b| &self.bindings[b].value)
    }

    fn passes(&self, conditions: &[Condition], depth: usize) -> bool {
        conditions.iter().all(|c| match &c.on {
            Operand::Text(b) => {
                let b = &self.bindings[*b];
                b.resolved && b.value.trim().is_empty() == c.negate
            }
            // (bounded: two elements may wait for each other)
            Operand::Shown(name) => {
                let item = self.by_name(name).and_then(|id| self.items.get(&id));
                (depth < 4 && item.is_some_and(|i| self.shows(i, depth + 1))) != c.negate
            }
        })
    }

    fn shows(&self, item: &Item, depth: usize) -> bool {
        if !self.passes(&item.conditions, depth) {
            return false;
        }
        let has_value = || item.value.is_some_and(|b| self.bindings[b].is_set());
        match &item.kind {
            Kind::Gallery { .. } => false,
            Kind::Image(_) | Kind::Qr(_) | Kind::Info(_) | Kind::Player(_) => has_value(),
            Kind::Button(b) if b.press == Press::Open => has_value(),
            Kind::Slider(_) | Kind::Button(_) | Kind::Cycler(_) | Kind::Graph(_) => true,
        }
    }

    #[must_use]
    pub fn is_visible(&self, id: ItemId) -> bool {
        self.items.get(&id).is_some_and(|i| self.shows(i, 0))
    }

    #[must_use]
    pub fn is_tab_visible(&self, tab: usize) -> bool {
        self.tabs
            .get(tab)
            .is_some_and(|t| self.passes(&t.conditions, 0))
    }

    #[must_use]
    pub fn is_enabled(&self, item: &Item) -> bool {
        item.enabled.is_none_or(|b| self.bindings[b].is_set())
    }

    /// Whether `player` shows its bars.
    #[must_use]
    pub fn shows_bars(&self, player: &Player) -> bool {
        player.visualiser.is_none_or(|b| self.bindings[b].is_set())
    }

    /// Takes the answer to `binding`.
    pub fn answer(&mut self, binding: BindingId, value: String) -> Changed {
        let b = &mut self.bindings[binding];
        let was_set = b.is_set();
        let changed = !b.resolved || b.value != value;
        b.value = value;
        b.resolved = true;
        let is_set = b.is_set();
        let owner = b.owner;
        // a graph adds a value at each reading, even the same
        let sampled =
            |id: &ItemId| matches!(self.items.get(id).map(|i| &i.kind), Some(Kind::Graph(_)));
        let mut result = match owner {
            Some(id) if changed || sampled(&id) => self.apply_value(id),
            _ => Changed::default(),
        };
        result.layout |= was_set != is_set;
        result
    }

    /// Reads the value of `id` into what it shows.
    fn apply_value(&mut self, id: ItemId) -> Changed {
        let mut changed = Changed::default();
        let Some(item) = self.items.get_mut(&id) else {
            return changed;
        };
        let value = item.value.map_or("", |b| &self.bindings[b].value);
        match &mut item.kind {
            Kind::Graph(graph) => {
                if let Some(n) = first_number(value) {
                    graph.push(n);
                    changed.history = true;
                }
            }
            Kind::Qr(qr) => qr.modules = Modules::encode(value),
            Kind::Image(_) => changed.picture = Some(id),
            Kind::Player(player) => {
                if let Some(track) = Track::parse(value) {
                    if track.cover != player.track.cover {
                        changed.picture = Some(id);
                    }
                    player.track = track;
                }
            }
            Kind::Gallery { .. } => {
                let json = value.to_owned();
                changed.removed = self.fill_gallery(id, &json);
                changed.layout = true;
            }
            Kind::Slider(_) | Kind::Button(_) | Kind::Cycler(_) | Kind::Info(_) => {}
        }
        changed
    }

    /// Replaces the buttons of the gallery `id` by the ones of `json`: a
    /// list of `id`, `title`, `subtitle` and `image`. The items gone.
    fn fill_gallery(&mut self, id: ItemId, json: &str) -> Vec<ItemId> {
        let Some(gallery) = self.items.get_mut(&id) else {
            return Vec::new();
        };
        let Kind::Gallery {
            action,
            confirm,
            tiles,
        } = &mut gallery.kind
        else {
            return Vec::new();
        };
        let removed = std::mem::take(tiles);
        let (action, confirm) = (action.clone(), confirm.clone());
        let conditions = gallery.conditions.clone();
        for old in &removed {
            self.items.remove(old);
        }
        let doc = Document::parse(json.as_bytes());
        let entries = match doc.root() {
            Value::Array(entries) => entries.as_slice(),
            _ => &[],
        };
        let mut added = Vec::new();
        for entry in entries.iter().filter(|e| e.is_object()) {
            let text = |key| match entry.get(key) {
                Value::Int(i) => i.to_string(),
                other => other.get_string().into_owned(),
            };
            let mut button = Button::new(Press::Run {
                command: action.command.replace("{id}", &text("id")),
                confirm: confirm.clone(),
            });
            button.sub_caption = text("subtitle");
            button.picture = Some(text("image"));
            let mut item = Item {
                kind: Kind::Button(button),
                label: String::new(),
                caption: String::new(),
                value: None,
                conditions: conditions.clone(),
                enabled: None,
                disabled_caption: String::new(),
                after: action.after.clone(),
                update: action.update.clone(),
                running: 0,
                chip: String::new(),
            };
            item.set_label(&text("title"));
            added.push(self.insert(item));
        }
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.items.contains(&id)) {
            tab.items.retain(|i| !removed.contains(i));
            let at = tab.items.iter().position(|&i| i == id).map_or(0, |i| i + 1);
            tab.items.splice(at..at, added.iter().copied());
        }
        if let Some(Item {
            kind: Kind::Gallery { tiles, .. },
            ..
        }) = self.items.get_mut(&id)
        {
            *tiles = added;
        }
        removed
    }

    /// The bindings of `id` holding commands.
    pub fn bindings_of(&self, id: ItemId) -> impl Iterator<Item = BindingId> + use<> {
        let item = self.items.get(&id);
        let detail = item.and_then(|i| match &i.kind {
            Kind::Graph(g) => g.detail,
            _ => None,
        });
        let all = [
            item.and_then(|i| i.value),
            detail,
            item.and_then(|i| i.enabled),
        ];
        all.into_iter().flatten()
    }
}

#[cfg(test)]
mod tests;
