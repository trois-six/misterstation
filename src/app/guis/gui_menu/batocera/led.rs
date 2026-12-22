//! LED HARDWARE in the SYSTEM SETTINGS of a Batocera installation: the
//! LED rows of Batocera's `openSystemSettings` (upstream moved them to
//! `GuiControllersSettings`), with the modes and the battery levels of
//! upstream 898d007d.
//!
//! * ENABLE LED (`led.enabled`), applied at once.
//! * LED MODE (`led.mode`): STATIC, RAINBOW, CHROMA, PULSE or BATTERY;
//!   changing to or from BATTERY opens the menu again with its rows.
//! * COLOR PRESET, RED, GREEN and BLUE (`led.colour`), applied while the
//!   sliders move; a colour chosen brings the static mode back.
//! * BATTERY LEVELS (`led.battery.levels`, `.charging`, `.full`): a bar of
//!   the levels and their editor.
//! * LED BRIGHTNESS (`led.brightness`).
//!
//! A single-colour LED has only ENABLE LED. Without an LED in
//! `/sys/class/leds` there are no rows, and nothing here exists outside a
//! Batocera installation.
//!
//! Cost: SYSTEM SETTINGS lists `/sys/class/leds` once (the LED type is
//! then kept); in battery mode it runs `batocera-led-handheld
//! battery_profile` once per opening, as the editor does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::super::super::gui_settings::{self, GuiSettings, SaveFuncs};
use super::super::{
    GuiComponent, GuiComponentBase, OptionListComponent, SliderComponent, SwitchComponent,
    Transform, gui_component, math, n_, renderer, string_util, system_conf, tr, window,
};
use super::{LiveSlider, option_list};
use crate::app::api_system;
use crate::core::components::menu_theme::menu_theme;
use crate::core::gui_component::ComponentId;
use crate::core::theme_data;

/// `ledColourPresets()`: the colour presets, as `RRGGBB`.
const COLOUR_PRESETS: [(&str, &str); 9] = [
    (n_("RED"), "FF0000"),
    (n_("ORANGE"), "FF5000"),
    (n_("YELLOW"), "FFC800"),
    (n_("GREEN"), "00FF00"),
    (n_("CYAN"), "00FFFF"),
    (n_("BLUE"), "0000FF"),
    (n_("PURPLE"), "8000FF"),
    (n_("PINK"), "FF00A5"),
    (n_("WHITE"), "FFFFFF"),
];

/// `RRGGBB` as a number.
fn parse_rgb(colour: &str) -> Option<u32> {
    (colour.len() == 6)
        .then(|| u32::from_str_radix(colour, 16).ok())
        .flatten()
}

/// `RRGGBB` as `led.colour` holds it: `R G B`.
fn conf_colour(rgb: u32) -> String {
    format!("{} {} {}", rgb >> 16, (rgb >> 8) & 0xFF, rgb & 0xFF)
}

// ---- the levels --------------------------------------------------------------

/// A level of the battery mode: the colour from a battery level up.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Level {
    from: i32,
    /// `RRGGBB`, or a name of the LED daemon's (`ESCOLOR`).
    colour: String,
    /// `""`, `BLINK` or `PULSE`.
    effect: String,
}

impl Level {
    /// `[EFFECT_]colour`.
    fn parse(from: i32, value: &str) -> Self {
        let effect = ["BLINK", "PULSE"].into_iter().find(|effect| {
            value
                .strip_prefix(effect)
                .is_some_and(|rest| rest.starts_with('_'))
        });
        match effect {
            Some(effect) => Self {
                from,
                colour: value[effect.len() + 1..].to_owned(),
                effect: effect.to_owned(),
            },
            None => Self {
                from,
                colour: value.to_owned(),
                effect: String::new(),
            },
        }
    }
}

/// What `batocera-led-handheld battery_profile` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Profile {
    levels: Vec<Level>,
    charging: String,
    full: String,
}

impl Profile {
    /// From the lines of the script; Batocera's defaults for what is not
    /// there.
    fn parse(lines: &[String]) -> Self {
        let mut profile = Self {
            levels: Vec::new(),
            charging: "PULSE".to_owned(),
            full: "BLINK_00FF00".to_owned(),
        };
        for line in lines {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "charging" => value.clone_into(&mut profile.charging),
                "full" => value.clone_into(&mut profile.full),
                _ if key.starts_with(|c: char| c.is_ascii_digit()) => {
                    let from = string_util::to_integer(key).clamp(0, 100);
                    profile.levels.push(Level::parse(from, value));
                }
                _ => {}
            }
        }
        profile
    }

    /// Written to `batocera.conf`, which the LED daemon reads every few
    /// seconds.
    fn save(&self) {
        let mut levels: Vec<&Level> = self.levels.iter().collect();
        levels.sort_by_key(|level| level.from);
        let levels: Vec<String> = levels
            .into_iter()
            .map(|level| {
                let separator = if level.effect.is_empty() { "" } else { "_" };
                format!("{}:{}{separator}{}", level.from, level.effect, level.colour)
            })
            .collect();
        save_battery_conf(&levels.join(","), &self.charging, &self.full);
    }
}

fn save_battery_conf(levels: &str, charging: &str, full: &str) {
    system_conf::set("led.battery.levels", levels);
    system_conf::set("led.battery.charging", charging);
    system_conf::set("led.battery.full", full);
    system_conf::save();
}

// ---- the bar -----------------------------------------------------------------

/// `class BatteryLedBar`: the levels drawn as a 0-100 % bar.
struct BatteryLedBar {
    base: GuiComponentBase,
    /// The first percent, the colour and whether it blinks.
    levels: Vec<(i32, u32, bool)>,
    /// Milliseconds, within a second.
    time: i32,
}

impl BatteryLedBar {
    fn new(levels: &[Level]) -> Self {
        let (red, green, blue) = api_system::get_led_colours();
        let es_colour = [red, green, blue]
            .iter()
            .fold(0, |rgb, v| (rgb << 8) | v.clamp(&0, &255).cast_unsigned());
        let levels = levels
            .iter()
            .map(|level| {
                // PULSE and BLINK blink on the bar, PULSE alone uses the
                // EmulationStation colour
                let alone = matches!(level.colour.as_str(), "PULSE" | "BLINK");
                let rgb = if alone || level.colour == "ESCOLOR" {
                    es_colour
                } else {
                    parse_rgb(&level.colour).unwrap_or(0x40_4040)
                };
                let blinks = alone || !level.effect.is_empty();
                (level.from, (rgb << 8) | 0xFF, blinks)
            })
            .collect();
        let mut bar = Self {
            base: GuiComponentBase::new(),
            levels,
            time: 0,
        };
        let share = if theme_data::environment().small_screen {
            0.25
        } else {
            0.15
        };
        bar.set_size(
            math::to_f32(renderer::get_screen_width()) * share,
            menu_theme().text_font().get_letter_height(),
        );
        bar
    }
}

impl GuiComponent for BatteryLedBar {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn update(&mut self, delta_time: i32) {
        let dimmed = self.time >= 500;
        self.time = (self.time + delta_time) % 1000;
        if dimmed != (self.time >= 500) && self.levels.iter().any(|l| l.2) {
            crate::core::frame_elision::request();
        }
        self.base.update_self(delta_time);
        self.base.update_children(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        let trans = *parent_trans * self.get_transform();
        renderer::set_matrix(&trans);
        let size = self.base.size();
        let draw = |from: i32, to: i32, colour: u32| {
            let x = size.x * math::to_f32(from) / 100.0;
            let width = size.x * math::to_f32(to - from) / 100.0;
            renderer::draw_rect(x, 0.0, width, size.y, colour, colour);
        };
        draw(0, 100, 0x4040_40FF);
        for (i, &(from, colour, blinks)) in self.levels.iter().enumerate() {
            let to = self.levels.get(i + 1).map_or(100, |next| next.0);
            let colour = if blinks && self.time >= 500 {
                (colour & 0xFFFF_FF00) | 0x40
            } else {
                colour
            };
            draw(from, to.max(from), colour);
        }
    }
}

// ---- the rows ----------------------------------------------------------------

/// LED HARDWARE (an LED was found) and LED BRIGHTNESS; `at_mode`: the
/// cursor on LED MODE.
pub(super) fn add_led_rows(s: &mut GuiSettings, at_mode: bool) {
    let led = api_system::get_led();
    let monochrome = api_system::is_led_monochrome();
    if let Some(colours) = led {
        s.add_group(tr("LED HARDWARE"));
        add_enable_row(s);
        // Only display RGB color sliders and modes if the hardware is NOT
        // monochrome
        if !monochrome {
            add_mode_rows(s, colours, at_mode);
        }
    }

    // LED brightness
    if !monochrome && let Some(led_brightness) = api_system::get_led_brightness() {
        let slider = gui_component::make(SliderComponent::new(0.0, 100.0, 1.0, "%"));
        slider.borrow_mut().set_value(math::to_f32(led_brightness));
        let live = LiveSlider::new(slider, |value| {
            let value = math::trunc_i32(math::round(value));
            api_system::set_led_brightness(value);
            system_conf::set("led.brightness", &value.to_string());
        });
        s.add_with_label(tr("LED BRIGHTNESS"), gui_component::make(live));
    }
}

/// ENABLE LED: applied at once like LED MODE, the LED daemon reads
/// `batocera.conf`.
fn add_enable_row(s: &mut GuiSettings) {
    let enabled = gui_component::make(SwitchComponent::new(false));
    enabled.borrow_mut().set_state(api_system::is_led_enabled());
    s.add_with_label(tr("ENABLE LED"), enabled.clone());
    let weak = Rc::downgrade(&enabled);
    let apply = move || {
        if let Some(switch) = weak.upgrade() {
            let state = switch.borrow().get_state();
            if state != api_system::is_led_enabled() {
                api_system::set_led_enabled(state);
            }
        }
    };
    // (the switch is borrowed while it calls)
    let deferred = apply.clone();
    enabled
        .borrow_mut()
        .set_on_changed_callback(Some(Rc::new(move || window::defer(deferred.clone()))));
    s.add_save_func(move || {
        let _keep = &enabled;
        apply();
    });
}

/// LED MODE, then the rows of the mode the menu opens in.
fn add_mode_rows(s: &mut GuiSettings, colours: (i32, i32, i32), at_mode: bool) {
    let mut current = system_conf::get("led.mode");
    if current.is_empty() {
        current = "static".to_owned();
    }
    let battery = current == "battery";
    let mode = option_list(
        tr("LED MODE"),
        &[
            (tr("STATIC"), "static"),
            (tr("RAINBOW"), "rainbow"),
            (tr("CHROMA"), "chroma"),
            (tr("PULSE"), "pulse"),
            (tr("BATTERY"), "battery"),
        ],
        &current,
    );
    s.add_with_label_ex(tr("LED MODE"), Some(mode.clone()), at_mode, None);

    // Track if sliders were adjusted so we can revert mode back to static
    let slider_changed = Rc::new(Cell::new(false));

    // the battery mode shows its levels instead of the colour, reopen the
    // menu to switch
    let id = s.id();
    let changed = slider_changed.clone();
    mode.borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(move |mode: &String| {
            if (mode == "battery") != battery {
                changed.set(false);
                window::defer(move || reopen(id));
            }
        })));

    if battery {
        let profile = Profile::parse(&api_system::get_led_battery_profile());
        let bar = gui_component::make(BatteryLedBar::new(&profile.levels));
        let edit = move || open_battery_levels(id);
        s.add_with_label_ex(tr("BATTERY LEVELS"), Some(bar), false, Some(Rc::new(edit)));
        s.add_entry(
            tr("EDIT BATTERY LEVELS"),
            true,
            Some(Rc::new(edit)),
            false,
            false,
        );
    } else {
        add_colour_rows(s, colours, &slider_changed);
    }

    s.add_save_func(move || {
        let mode = if slider_changed.get() {
            "static".to_owned()
        } else {
            mode.borrow().get_selected()
        };
        if mode != system_conf::get("led.mode") {
            api_system::set_led_mode(&mode);
        }
    });
}

/// COLOR PRESET, RED, GREEN and BLUE. `colours`: the LED's, for what
/// `led.colour` does not say.
fn add_colour_rows(s: &mut GuiSettings, colours: (i32, i32, i32), slider_changed: &Rc<Cell<bool>>) {
    let mut colour = system_conf::get("led.colour");
    if colour.is_empty() {
        colour = "255 0 165".to_owned();
    }
    // ss >> red >> green >> blue: the values read until one fails
    let mut values = [colours.0, colours.1, colours.2];
    let words = colour.split_whitespace().map_while(|w| w.parse().ok());
    for (value, word) in values.iter_mut().zip(words) {
        *value = word;
    }

    let sliders: Rc<[Rc<RefCell<SliderComponent>>; 3]> = Rc::new(values.map(|value| {
        let mut slider = SliderComponent::new(0.0, 255.0, 1.0, "");
        slider.set_value(math::to_f32(value));
        gui_component::make(slider)
    }));

    // presets on top of the sliders, which still give any colour
    let presets: Vec<(&str, String)> = COLOUR_PRESETS
        .iter()
        .filter_map(|(name, rgb)| Some((tr(name), conf_colour(parse_rgb(rgb)?))))
        .collect();
    let mut options = vec![(tr("CUSTOM"), "custom")];
    options.extend(presets.iter().map(|(name, value)| (*name, value.as_str())));
    let preset = option_list(tr("COLOR PRESET"), &options, &colour);
    let all = sliders.clone();
    preset
        .borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(move |colour: &String| {
            // (`custom` has no numbers: the sliders stay)
            let values = colour.split_whitespace().filter_map(|w| w.parse().ok());
            for (slider, value) in all.iter().zip(values) {
                slider.borrow_mut().set_value(value);
            }
        })));
    s.add_with_label(tr("COLOR PRESET"), preset);

    for (i, label) in [tr("RED"), tr("GREEN"), tr("BLUE")].into_iter().enumerate() {
        let (all, changed) = (sliders.clone(), slider_changed.clone());
        let live = LiveSlider::new(sliders[i].clone(), move |_| {
            let [r, g, b] = [0, 1, 2].map(|j| math::trunc_i32(all[j].borrow().get_value()));
            changed.set(true);
            api_system::set_led_colours(r, g, b);
            system_conf::set("led.colour", &format!("{r} {g} {b}"));
        });
        s.add_with_label(label, gui_component::make(live));
    }
}

/// `save(); delete this; openControllersSettings(window, 3)`: the menu
/// `id` saved and opened again, the cursor on LED MODE.
fn reopen(id: ComponentId) {
    gui_settings::delete_gui(id);
    super::system::open_system_settings_at(true);
}

// ---- the editor --------------------------------------------------------------

/// `openLEDBatteryLevels`: how many levels, from which battery level, the
/// colour and effect of each, and while charging. `parent`: the menu that
/// shows the bar, opened again when this one closes.
fn open_battery_levels(parent: ComponentId) {
    let mut profile = Profile::parse(&api_system::get_led_battery_profile());
    if profile.levels.is_empty() {
        profile.levels.push(Level::parse(0, "00FF00"));
    }
    profile.levels[0].from = 0;
    let count = profile.levels.len();
    let profile = Rc::new(RefCell::new(profile));

    let mut s = GuiSettings::new(tr("BATTERY LEVELS"));
    let id = s.id();
    let save_funcs = s.save_handle();

    add_count_row(&mut s, &profile, id, parent);
    for i in 0..count {
        add_level_rows(&mut s, &profile, i);
    }

    s.add_group(tr("CHARGER PLUGGED IN"));
    let (charging, full) = {
        let p = profile.borrow();
        (p.charging.clone(), p.full.clone())
    };
    let p = profile.clone();
    add_plugged_row(&mut s, tr("WHILE CHARGING"), &charging, move |value| {
        value.clone_into(&mut p.borrow_mut().charging);
    });
    let p = profile.clone();
    add_plugged_row(&mut s, tr("WHEN FULL"), &full, move |value| {
        value.clone_into(&mut p.borrow_mut().full);
    });

    let funcs = save_funcs.clone();
    s.add_entry(
        tr("RESET TO DEFAULT"),
        false,
        Some(Rc::new(move || {
            save_battery_conf("", "", "");
            rebuild(&funcs, id, parent);
        })),
        false,
        false,
    );

    s.add_save_func(move || profile.borrow().save());
    // back in the led menu, redraw the bar
    s.on_finalize(move || window::defer(move || reopen(parent)));

    window::push_gui(gui_component::make(s));
}

/// The editor `id` closed without saving, and opened again.
fn rebuild(save_funcs: &Rc<SaveFuncs>, id: ComponentId, parent: ComponentId) {
    save_funcs.clear();
    window::defer(move || {
        gui_settings::delete_gui(id);
        open_battery_levels(parent);
    });
}

/// NUMBER OF LEVELS: the menu is rebuilt with the new number.
fn add_count_row(
    s: &mut GuiSettings,
    profile: &Rc<RefCell<Profile>>,
    id: ComponentId,
    parent: ComponentId,
) {
    let count = OptionListComponent::<usize>::new(tr("NUMBER OF LEVELS"), false);
    {
        let mut list = count.borrow_mut();
        let current = profile.borrow().levels.len();
        for n in 1..=8 {
            list.add(&n.to_string(), n, n == current);
        }
        if !list.has_selection() {
            list.select_first_item();
        }
    }
    s.add_with_label(tr("NUMBER OF LEVELS"), count.clone());

    let (profile, save_funcs) = (profile.clone(), s.save_handle());
    count
        .borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(move |n: &usize| {
            let mut p = profile.borrow_mut();
            while p.levels.len() < *n {
                let last = p.levels.last().map_or(0, |level| level.from);
                p.levels.push(Level::parse((last + 10).min(100), "00FF00"));
            }
            p.levels.truncate(*n);
            p.save();
            rebuild(&save_funcs, id, parent);
        })));
}

/// LEVEL `i + 1`: FROM BATTERY LEVEL (0 for the first one), COLOR and
/// EFFECT.
fn add_level_rows(s: &mut GuiSettings, profile: &Rc<RefCell<Profile>>, i: usize) {
    let level = profile.borrow().levels[i].clone();
    s.add_group(&tr("LEVEL %i").replace("%i", &(i + 1).to_string()));

    if i > 0 {
        let slider = gui_component::make(SliderComponent::new(1.0, 100.0, 1.0, "%"));
        slider.borrow_mut().set_value(math::to_f32(level.from));
        let p = profile.clone();
        let live = LiveSlider::new(slider, move |value| {
            p.borrow_mut().levels[i].from = math::trunc_i32(value);
        });
        s.add_with_label(tr("FROM BATTERY LEVEL"), gui_component::make(live));
    }

    let custom = format!("#{}", level.colour);
    let mut colours: Vec<(&str, &str)> = COLOUR_PRESETS
        .iter()
        .map(|(name, rgb)| (tr(name), *rgb))
        .collect();
    if !colours.iter().any(|(_, rgb)| *rgb == level.colour) {
        colours.push((&custom, &level.colour));
    }
    let p = profile.clone();
    add_choice(s, tr("COLOR"), &colours, &level.colour, move |value| {
        value.clone_into(&mut p.borrow_mut().levels[i].colour);
    });

    let effects = [
        (tr("FIXED"), ""),
        (tr("BLINK"), "BLINK"),
        (tr("PULSE"), "PULSE"),
    ];
    let p = profile.clone();
    add_choice(s, tr("EFFECT"), &effects, &level.effect, move |value| {
        value.clone_into(&mut p.borrow_mut().levels[i].effect);
    });
}

/// What the LED shows with the charger plugged in; a value of the
/// daemon's that is not listed is kept as it is.
fn add_plugged_row(s: &mut GuiSettings, label: &str, current: &str, set: impl Fn(&str) + 'static) {
    let mut values = vec![
        (tr("PULSE LEVEL COLOR"), "PULSE"),
        (tr("LEVEL COLOR"), "LEVEL"),
        (tr("GREEN"), "00FF00"),
        (tr("BLINKING GREEN"), "BLINK_00FF00"),
        (tr("PULSING GREEN"), "PULSE_00FF00"),
    ];
    if !values.iter().any(|(_, value)| *value == current) {
        values.push((current, current));
    }
    add_choice(s, label, &values, current, set);
}

/// A row choosing one of `values`, given to `set` when it changes.
fn add_choice(
    s: &mut GuiSettings,
    label: &str,
    values: &[(&str, &str)],
    current: &str,
    set: impl Fn(&str) + 'static,
) {
    let list = option_list(label, values, current);
    list.borrow_mut()
        .set_selected_changed_callback(Some(Rc::new(move |value: &String| set(value))));
    s.add_with_label(label, list);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(lines: &[&str]) -> Profile {
        let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        Profile::parse(&lines)
    }

    #[test]
    fn profiles_are_read_with_batoceras_defaults() {
        let p = profile(&["0=BLINK_FF0000", "20=FFC800", "x=1", "bad", "60=ESCOLOR"]);
        assert_eq!(
            p.levels,
            [
                Level {
                    from: 0,
                    colour: "FF0000".to_owned(),
                    effect: "BLINK".to_owned()
                },
                Level {
                    from: 20,
                    colour: "FFC800".to_owned(),
                    effect: String::new()
                },
                Level {
                    from: 60,
                    colour: "ESCOLOR".to_owned(),
                    effect: String::new()
                },
            ]
        );
        assert_eq!((&*p.charging, &*p.full), ("PULSE", "BLINK_00FF00"));
        let p = profile(&["charging=LEVEL", "full=00FF00"]);
        assert_eq!((&*p.charging, &*p.full), ("LEVEL", "00FF00"));
    }

    #[test]
    fn the_bar_uses_the_daemons_names() {
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        crate::core::system_conf::reset_conf();
        system_conf::set("led.colour", "1 2 3");
        let p = profile(&["0=PULSE", "10=ESCOLOR", "20=PULSE_0000FF", "30=?"]);
        let bar = BatteryLedBar::new(&p.levels);
        assert_eq!(
            bar.levels,
            [
                (0, 0x0102_03FF, true),
                (10, 0x0102_03FF, false),
                (20, 0x0000_FFFF, true),
                (30, 0x4040_40FF, false),
            ]
        );
        crate::core::system_conf::reset_conf();
    }
}
