//! A window with a title, a QR code and a text under it: the pairing with
//! RomM (Batocera's `GuiRommPairing`, see [`super::gui_romm_pairing`]) and
//! the address of the web page ([`GuiQrCode`]).

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::romm::qr::QrCode;
use crate::core::components::menu_theme::menu_theme;
use crate::core::components::nine_patch_component::NinePatchComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::gui_component::{self, GuiComponent, GuiComponentBase};
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{self, Input, InputConfig};
use crate::core::locale::tr;
use crate::core::math::{Transform, Vec2, Vec3};
use crate::core::renderer;
use crate::core::resources::font::{Alignment, DEFAULT_LINE_SPACING};
use crate::core::window;

/// The quiet zone around a QR code, in modules.
const QUIET: usize = 4;

/// Dark modules in a row of the code: column, row, length.
type Run = (usize, usize, usize);

/// What such a window shows.
pub struct QrPanel {
    background: Rc<RefCell<NinePatchComponent>>,
    title: Rc<RefCell<TextComponent>>,
    message: Rc<RefCell<TextComponent>>,
    /// The runs of dark modules and the side of the code.
    code: Option<(Vec<Run>, usize)>,
}

impl QrPanel {
    /// The panel, its texts made children of `base`.
    pub(crate) fn new(base: &mut GuiComponentBase, title: &str, message: &str) -> Self {
        let theme = menu_theme();
        let mut frame = NinePatchComponent::new(&theme.frame.path);
        theme.apply_frame(&mut frame);
        let text = |text: &str, font, color| {
            gui_component::make(TextComponent::with_text(
                text,
                font,
                color,
                Alignment::Center,
            ))
        };
        let panel = Self {
            background: gui_component::make(frame),
            title: text(title, theme.title_font(), theme.title_color),
            message: text(message, theme.text_font(), theme.text_color),
            code: None,
        };
        base.add_child(panel.background.clone());
        base.add_child(panel.title.clone());
        base.add_child(panel.message.clone());
        panel
    }

    /// Gives `gui` its size and its place, in the middle of the screen.
    pub fn place(gui: &mut dyn GuiComponent) {
        #[allow(clippy::cast_precision_loss)]
        let screen = Vec2::new(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        let part = if screen.x < 640.0 || screen.y < 400.0 {
            Vec2::new(0.95, 0.95)
        } else {
            Vec2::new(0.6, 0.85)
        };
        let size = Vec2::new((screen.x * part.x).round(), (screen.y * part.y).round());
        gui.set_size(size.x, size.y);
        gui.set_position(
            ((screen.x - size.x) / 2.0).round(),
            ((screen.y - size.y) / 2.0).round(),
            0.0,
        );
    }

    /// The code of `text`, or none.
    pub fn set_code(&mut self, text: Option<&str>) {
        self.code = text
            .and_then(QrCode::new)
            .map(|code| (code.runs(), code.size));
    }

    pub fn set_message(&self, text: &str) {
        self.message.borrow_mut().set_text(text);
    }

    /// The text under the code.
    #[cfg(test)]
    pub(crate) fn message(&self) -> String {
        self.message.borrow().get_value()
    }

    /// Whether a code is shown.
    #[cfg(test)]
    pub(crate) fn has_code(&self) -> bool {
        self.code.is_some()
    }

    /// The square the code goes in: what the texts leave.
    fn code_area(&self, area: Vec2) -> (f32, f32, f32) {
        let top = self.title.borrow().get_size().y;
        let bottom = self.message.borrow().get_position().y;
        let side = (bottom - top).min(area.x * 0.9).max(0.0);
        (
            (area.x - side) / 2.0,
            top + (bottom - top - side) / 2.0,
            side,
        )
    }

    /// Places the texts in a window of this size.
    pub fn layout(&self, size: Vec2) {
        let theme = menu_theme();
        let title = (theme.title_font().get_height(DEFAULT_LINE_SPACING) * 1.2).round();
        // four lines
        let message = (theme.text_font().get_height(DEFAULT_LINE_SPACING) * 4.2).round();
        self.title.borrow_mut().set_size(size.x, title);
        {
            let mut m = self.message.borrow_mut();
            m.set_position((size.x * 0.04).round(), size.y - message, 0.0);
            m.set_size((size.x * 0.92).round(), message);
        }
        self.background
            .borrow_mut()
            .fit_to(size, Vec3::ZERO, Vec2::new(-32.0, -32.0));
    }

    /// Draws the code of a window of this size.
    pub fn render_code(&self, size: Vec2, trans: &Transform) {
        let Some((runs, modules)) = &self.code else {
            return;
        };
        let (x, y, room) = self.code_area(size);
        #[allow(clippy::cast_precision_loss)]
        let count = (modules + 2 * QUIET) as f32;
        // whole pixels: a scanner needs even modules
        let module = (room / count).floor().max(1.0);
        let full = module * count;
        let (x, y) = (
            (x + (room - full) / 2.0).round(),
            (y + (room - full) / 2.0).round(),
        );
        renderer::set_matrix(trans);
        renderer::draw_rect(x, y, full, full, 0xFFFF_FFFF, 0xFFFF_FFFF);
        for &(column, row, length) in runs {
            #[allow(clippy::cast_precision_loss)]
            let at = |n: usize| (n + QUIET) as f32 * module;
            #[allow(clippy::cast_precision_loss)]
            let width = length as f32 * module;
            renderer::draw_rect(
                x + at(column),
                y + at(row),
                width,
                module,
                0x0000_00FF,
                0x0000_00FF,
            );
        }
    }
}

/// A QR code to scan, until the user goes back.
pub struct GuiQrCode {
    base: GuiComponentBase,
    panel: QrPanel,
}

impl GuiQrCode {
    /// `message` under the code of `text`.
    pub(crate) fn new(title: &str, message: &str, text: &str) -> Self {
        let mut base = GuiComponentBase::new();
        let mut panel = QrPanel::new(&mut base, title, message);
        panel.set_code(Some(text));
        let mut gui = Self { base, panel };
        QrPanel::place(&mut gui);
        gui
    }

    #[cfg(test)]
    pub(crate) fn panel(&self) -> &QrPanel {
        &self.panel
    }
}

impl GuiComponent for GuiQrCode {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn on_size_changed(&mut self) {
        self.panel.layout(self.base.size());
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        if input.value != 0
            && (config.is_mapped_to(input_config::button_back(), input)
                || config.is_mapped_to(input_config::button_ok(), input))
        {
            window::remove_gui(self.base.id());
        }
        true
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }
        let trans = *parent_trans * self.get_transform();
        self.base.render_children(&trans);
        self.panel.render_code(self.base.size(), &trans);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        vec![(
            input_config::button_back().to_owned(),
            tr("BACK").to_owned(),
        )]
    }
}
