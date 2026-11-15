//! What the `batocera` theme dialect reads from outside the theme files:
//! the forced dialect, the architecture (`ifArch`), the screen
//! (`tinyScreen`, `verticalScreen`, `screen.*`), the language (`lang`),
//! the region, a few settings (`ifHelpPrompts`, subset selections,
//! `settings.*`, `global.*`).
//!
//! `ThemeData` never reads the settings or the renderer itself (theme
//! loading stays free of global state, and the `retropie` dialect reads
//! nothing at all): the application builds a [`ThemeEnvironment`] when it
//! (re)loads the themes and installs it with [`set_environment`]. Without
//! one, a default environment is used (automatic dialect, English, region
//! `eu`, no settings).

use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

/// The `ThemeDialect` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialectSetting {
    /// Chosen per root theme file (`auto`, the default): `batocera` for a
    /// Batocera construct ES reads or rejects, so every theme ES loads
    /// keeps ES's parse.
    #[default]
    Auto,
    /// `auto` in MiSTer mode (owner's decision of 2026-11-14): also
    /// `batocera` for a Batocera-only construct ES silently ignores
    /// (Batocera-only views, features, root elements, variables, `$system`
    /// paths...), so a "dual" theme written for Batocera behaves as on
    /// Batocera. See [`on_mister`](Self::on_mister).
    AutoAny,
    /// Every theme is parsed by the strict ES parser.
    RetroPie,
    /// Every theme is parsed with Batocera's rules and extensions.
    Batocera,
}

impl DialectSetting {
    /// The value of the `ThemeDialect` setting: `retropie`, `batocera`,
    /// anything else is `auto` (made [`AutoAny`](Self::AutoAny) in MiSTer
    /// mode by [`on_mister`](Self::on_mister), never by the setting).
    pub fn from_setting(value: &str) -> Self {
        match value {
            "retropie" => Self::RetroPie,
            "batocera" => Self::Batocera,
            _ => Self::Auto,
        }
    }

    /// The dialect on the installation: on a Batocera installation `auto`
    /// is `batocera`, every theme being parsed by Batocera's rules as
    /// Batocera's ES does (owner's decision: Batocera's behavior there with
    /// every theme, a RetroPie theme's `menu` view styling the menus);
    /// elsewhere `auto` keeps ES's parse for every theme ES loads.
    pub fn on_installation(self, batocera_installation: bool) -> Self {
        if self == Self::Auto && batocera_installation {
            Self::Batocera
        } else {
            self
        }
    }

    /// The dialect in MiSTer mode (the MiSTer FPGA frontend): `auto`
    /// classifies a theme as a Batocera theme on any Batocera-only
    /// construct, the ones ES ignores included (owner's decision of
    /// 2026-11-14: MiSTer users install Batocera themes, and a Batocera
    /// theme whose Batocera parts ES merely ignores must behave as on
    /// Batocera, its `$system` sounds, menu and views included). Elsewhere
    /// (ES replacement) `auto` keeps ES's parse for every theme ES loads.
    pub fn on_mister(self, mister: bool) -> Self {
        if self == Self::Auto && mister {
            Self::AutoAny
        } else {
            self
        }
    }
}

/// Reads a setting by name, as text (`true` / `false` for booleans); `None`
/// when the setting does not exist. Must not create the setting.
pub type SettingLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Translates a message (`_()`).
pub type Translator = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// The inputs of the `batocera` dialect (see the module documentation).
#[derive(Clone)]
pub struct ThemeEnvironment {
    /// The `ThemeDialect` setting.
    pub dialect: DialectSetting,
    /// `getArchString()`: `mister` on the DE10-Nano, Batocera's board names
    /// on a Raspberry Pi (see [`arch_from_device_tree_model`]), `x86_64` /
    /// `x86` on a PC. Empty makes every `ifArch` / `ifNotArch` pass.
    pub arch: String,
    /// The render surface, for `screen.*` and `verticalScreen`.
    pub screen_width: i32,
    pub screen_height: i32,
    /// The output the render surface is shown on (the same size except on
    /// MiSTer, where the FPGA scaler magnifies the 640x360 surface to the
    /// video mode); 0 when unknown.
    pub output_width: i32,
    pub output_height: i32,
    /// `tinyScreen`: decided on the real **output** resolution (see
    /// [`is_small_screen`]), not the internal render size.
    pub small_screen: bool,
    /// `ScreenSettings::menuFontScale()`: the factor of the menu theme's
    /// fonts (see [`menu_font_scale`]), decided on the output.
    pub menu_font_scale: f32,
    /// `ScreenSettings::fontScale()`: the factor of every other font, on a
    /// Batocera installation only (`FontScale`, the rule of
    /// [`menu_font_scale`]); 1 elsewhere, where ES's sizes are kept.
    pub font_scale: f32,
    /// Batocera's default font: on a Batocera installation ES's default
    /// font paths (`FONT_PATH_REGULAR`, `FONT_PATH_LIGHT`) are Batocera's
    /// Linux default, `ubuntu_condensed.ttf` (see `Font::get`); ES's fonts
    /// elsewhere.
    pub batocera_fonts: bool,
    /// The language setting (`fr_FR`); empty is English.
    pub language: String,
    /// `ThemeRegionName` (empty is `eu`).
    pub region: String,
    /// `ShowHelpPrompts`.
    pub show_help_prompts: bool,
    /// `DrawClock` (`global.clock`).
    pub draw_clock: bool,
    /// `ClockMode12` (expression `time()`).
    pub clock_mode_12: bool,
    /// `ThemeSet`, for Batocera's theme name rules.
    pub theme_set: String,
    /// Any setting by name: subset selections (`ThemeColorSet`,
    /// `subset.<name>`, `subset.<system>.<name>`...), `settings.<name>`
    /// variables.
    pub settings: Option<SettingLookup>,
    /// `_()` for the expression functions; identity when `None`.
    pub translate: Option<Translator>,
}

impl fmt::Debug for ThemeEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThemeEnvironment")
            .field("dialect", &self.dialect)
            .field("arch", &self.arch)
            .field("screen_width", &self.screen_width)
            .field("screen_height", &self.screen_height)
            .field("output_width", &self.output_width)
            .field("output_height", &self.output_height)
            .field("small_screen", &self.small_screen)
            .field("menu_font_scale", &self.menu_font_scale)
            .field("font_scale", &self.font_scale)
            .field("batocera_fonts", &self.batocera_fonts)
            .field("language", &self.language)
            .field("region", &self.region)
            .field("show_help_prompts", &self.show_help_prompts)
            .field("draw_clock", &self.draw_clock)
            .field("clock_mode_12", &self.clock_mode_12)
            .field("theme_set", &self.theme_set)
            .field("settings", &self.settings.is_some())
            .field("translate", &self.translate.is_some())
            .finish()
    }
}

impl Default for ThemeEnvironment {
    fn default() -> Self {
        Self {
            dialect: DialectSetting::Auto,
            arch: default_arch().to_owned(),
            screen_width: 0,
            screen_height: 0,
            output_width: 0,
            output_height: 0,
            small_screen: false,
            menu_font_scale: 1.0,
            font_scale: 1.0,
            batocera_fonts: false,
            language: String::new(),
            region: String::new(),
            show_help_prompts: true,
            draw_clock: false,
            clock_mode_12: false,
            theme_set: String::new(),
            settings: None,
            translate: None,
        }
    }
}

impl ThemeEnvironment {
    /// The environment of the current settings (`ThemeDialect`, `Language`,
    /// `ThemeRegionName`, `ShowHelpPrompts`, `DrawClock`, `ClockMode12`,
    /// `ThemeSet`, `ForceSmallScreen`, `MenuFontScale`; any setting through
    /// [`setting`](Self::setting)), for a render surface of
    /// `screen_width` x `screen_height` shown on an output of
    /// `output_width` x `output_height` (the same sizes except on MiSTer,
    /// where the FPGA scaler magnifies the surface), on architecture
    /// `arch`. Reads the settings without creating missing ones.
    pub fn from_settings(
        arch: &str,
        screen_width: i32,
        screen_height: i32,
        output_width: i32,
        output_height: i32,
    ) -> Self {
        use crate::core::settings;

        Self {
            dialect: DialectSetting::from_setting(&settings::get_string_or("ThemeDialect", "auto"))
                .on_installation(crate::core::installation::is_batocera()),
            arch: arch.to_owned(),
            screen_width,
            screen_height,
            output_width,
            output_height,
            small_screen: is_small_screen(
                &settings::get_string_or("ForceSmallScreen", ""),
                output_width,
                output_height,
            ),
            menu_font_scale: menu_font_scale(
                &settings::get_string_or("MenuFontScale", ""),
                output_width,
                output_height,
            ),
            // Batocera's `fontScale` has `menuFontScale`'s rule
            font_scale: if crate::core::installation::is_batocera() {
                menu_font_scale(
                    &settings::get_string_or("FontScale", ""),
                    output_width,
                    output_height,
                )
            } else {
                1.0
            },
            batocera_fonts: crate::core::installation::is_batocera(),
            // Batocera's `system.language` (batocera.conf on a Batocera
            // installation, else the `Language` setting)
            language: crate::core::system_conf::get("system.language"),
            region: settings::get_string_or("ThemeRegionName", ""),
            show_help_prompts: settings::get_bool_or("ShowHelpPrompts", true),
            draw_clock: settings::get_bool_or("DrawClock", false),
            clock_mode_12: settings::get_bool_or("ClockMode12", false),
            theme_set: settings::get_string_or("ThemeSet", ""),
            settings: Some(Arc::new(lookup_setting)),
            translate: None,
        }
    }

    /// A setting's value, `None` when it does not exist or no lookup is
    /// installed.
    pub fn setting(&self, name: &str) -> Option<String> {
        self.settings.as_ref().and_then(|lookup| lookup(name))
    }

    /// A string setting, empty when missing.
    pub fn setting_or_empty(&self, name: &str) -> String {
        self.setting(name).unwrap_or_default()
    }

    /// `mLanguage`: the lower-case language without its region (`fr`),
    /// `en` by default.
    pub fn short_language(&self) -> String {
        let lang = self.language.split('_').next().unwrap_or("");
        if lang.is_empty() {
            "en".to_owned()
        } else {
            lang.to_ascii_lowercase()
        }
    }

    /// `mLangAndRegion`: the language setting (`fr_FR`), `en` by default.
    pub fn language_and_region(&self) -> String {
        if self.language.is_empty() {
            "en".to_owned()
        } else {
            self.language.clone()
        }
    }

    /// `mRegion`: `ThemeRegionName`, `eu` by default.
    pub fn region_or_default(&self) -> &str {
        if self.region.is_empty() {
            "eu"
        } else {
            &self.region
        }
    }

    /// `_()`: the UI catalog (feature T2) unless a translator is set.
    pub fn tr(&self, text: &str) -> String {
        match &self.translate {
            Some(t) => t(text),
            None => crate::core::locale::tr(text).to_owned(),
        }
    }

    /// `ngettext`.
    pub fn tr_plural(&self, singular: &str, plural: &str, n: u64) -> String {
        match &self.translate {
            Some(t) => t(if n == 1 { singular } else { plural }),
            None => crate::core::locale::ngettext(singular, plural, n).to_owned(),
        }
    }
}

/// Any setting as text (`true` / `false` for booleans), without creating
/// it: the settings module has no typed "does it exist" query for
/// booleans and numbers, so a value is taken as present when two different
/// defaults give the same result.
fn lookup_setting(name: &str) -> Option<String> {
    use crate::core::settings;

    if let Some(s) = settings::with_string(name, |v| v.map(str::to_owned)) {
        return Some(s);
    }
    let b = settings::get_bool_or(name, false);
    if b == settings::get_bool_or(name, true) {
        return Some(if b { "true" } else { "false" }.to_owned());
    }
    let i = settings::get_int_or(name, i32::MIN);
    if i == settings::get_int_or(name, i32::MAX) {
        return Some(i.to_string());
    }
    let f = settings::get_float_or(name, f32::MIN);
    if f == settings::get_float_or(name, f32::MAX) {
        // `std::to_string(float)`, like Batocera's `settings.*` variables
        return Some(format!("{f:.6}"));
    }
    None
}

/// The architecture name of the build target, used when the application
/// sets none (`getArchString()`'s compile-time fallback).
pub fn default_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        ""
    }
}

/// Batocera's architecture name of a Raspberry Pi from
/// `/proc/device-tree/model` (read once at startup by the caller); empty
/// when unknown. It is what `getArchString()` reads on Batocera for that
/// board, `/usr/share/batocera/batocera.arch`: the name of the Batocera
/// image the board runs, its SoC (`BR2_BATOCERA_ARCH`: `bcm2835` for the
/// Pi 1 and Zero, `bcm2836` for the Pi 2, `bcm2837` for the Pi 3 and Zero
/// 2, `bcm2711` for the Pi 4 and 400, `bcm2712` for the Pi 5 and 500). The
/// compile-time names after it in `getArchString()` (`rpi4`...) are only
/// reached without that file, which a Batocera installation always has.
pub fn arch_from_device_tree_model(model: &str) -> &'static str {
    let model = model.trim_end_matches('\0');
    let any = |names: &[&str]| names.iter().any(|n| model.contains(n));
    if any(&["Raspberry Pi 5", "Raspberry Pi Compute Module 5"]) {
        "bcm2712"
    } else if any(&["Raspberry Pi 4", "Raspberry Pi Compute Module 4"]) {
        "bcm2711"
    } else if any(&[
        "Raspberry Pi 3",
        "Raspberry Pi Compute Module 3",
        "Raspberry Pi Zero 2",
    ]) {
        "bcm2837"
    } else if model.contains("Raspberry Pi 2") {
        "bcm2836"
    } else if model.contains("Raspberry Pi") {
        "bcm2835"
    } else {
        ""
    }
}

/// `ScreenSettings::isSmallScreen`: the `ForceSmallScreen` setting when set
/// (`true` / anything else), else an output of 480 pixels or less in
/// either dimension. On MiSTer the output is the video mode the FPGA
/// scaler sends to the display (720p, 1080p...), not the 640x360 render
/// surface.
pub fn is_small_screen(force_small_screen: &str, output_width: i32, output_height: i32) -> bool {
    if !force_small_screen.is_empty() {
        return force_small_screen == "true";
    }
    output_width <= 480 || output_height <= 480
}

/// `ScreenSettings::menuFontScale`: the `MenuFontScale` setting when it is
/// a number above 0 and below 4, else 1.5 on an output below 320 pixels
/// in its smaller dimension, 1.31 below 720, 1 from 720 up. Batocera
/// decides on its render size, which is its output; here on the output
/// (as [`is_small_screen`]): on MiSTer the 640x360 surface shown at 720p
/// keeps its fonts, shown at 240p they are 1.5 times larger.
pub fn menu_font_scale(setting: &str, output_width: i32, output_height: i32) -> f32 {
    if let Ok(val) = setting.trim().parse::<f32>()
        && val > 0.0
        && val < 4.0
    {
        return val;
    }

    let sz = output_width.min(output_height);
    if sz < 320 {
        return 1.5; // GPI 320x240
    }

    if sz < 720 {
        // ODROID 480x320
        return 1.31;
    }

    1.0
}

/// `Renderer::getAspectRatio`: the nearest of Batocera's ratio names
/// (`16/9`, `4/3`...), in Batocera's (sorted) order on ties.
pub fn aspect_ratio(width: i32, height: i32) -> &'static str {
    const RATIOS: &[(&str, f32)] = &[
        ("1/1", 1.0),
        ("16/10", 16.0 / 10.0),
        ("16/15", 16.0 / 15.0),
        ("16/9", 16.0 / 9.0),
        ("19/12", 19.0 / 12.0),
        ("19/14", 19.0 / 14.0),
        ("2/1", 2.0),
        ("21/9", 21.0 / 9.0),
        ("3/2", 3.0 / 2.0),
        ("3/4", 3.0 / 4.0),
        ("30/17", 30.0 / 17.0),
        ("32/9", 32.0 / 9.0),
        ("4/1", 4.0),
        ("4/3", 4.0 / 3.0),
        ("5/4", 5.0 / 4.0),
        ("6/5", 6.0 / 5.0),
        ("7/9", 7.0 / 9.0),
        ("8/3", 8.0 / 3.0),
        ("8/7", 8.0 / 7.0),
        ("9/16", 9.0 / 16.0),
    ];
    let prop = if height == 0 {
        1.0
    } else {
        width as f32 / height as f32
    };
    let mut near = ("", f32::MAX);
    for &(name, ratio) in RATIOS {
        let dist = (prop - ratio).abs();
        if dist < near.1 {
            near = (name, dist);
        }
    }
    near.0
}

thread_local! {
    static ENVIRONMENT: RefCell<Option<Arc<ThemeEnvironment>>> = const { RefCell::new(None) };
}

/// Installs the environment of the next theme loads (on the UI thread),
/// and forgets the dialects detected so far.
pub fn set_environment(env: ThemeEnvironment) {
    ENVIRONMENT.with(|e| *e.borrow_mut() = Some(Arc::new(env)));
    super::clear_dialect_cache();
}

/// The current environment of the UI thread, to install on a worker thread
/// that loads themes (`ThreadedLoading`: the system themes load on
/// `ThreadPool` workers, whose thread-local environment would otherwise be
/// the default one: English, no screen size, no subset selections).
#[derive(Clone)]
pub struct EnvironmentSeed {
    env: ThemeEnvironment,
    /// The environment read the settings ([`ThemeEnvironment::from_settings`]).
    settings: bool,
}

// The seed goes to the loading threads: `Send` (checked here) since the
// environment's closures are `Send + Sync` (they are still taken out by
// `EnvironmentSeed::current`: the settings lookup is rebuilt on the worker,
// where it reads the process-wide settings).
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<EnvironmentSeed>();
};

impl EnvironmentSeed {
    /// The current environment (UI thread), without its closures. A
    /// translator set on it is not carried: workers translate with the
    /// process-wide catalog.
    pub fn current() -> Self {
        let mut env = (*environment()).clone();
        let settings = env.settings.take().is_some();
        env.translate = None;
        Self { env, settings }
    }

    /// Installs the environment on the current (worker) thread, for the
    /// theme loads it runs. Costs one clone of a few strings per system.
    pub fn install(self) {
        let mut env = self.env;
        if self.settings {
            env.settings = Some(Arc::new(lookup_setting));
        }
        ENVIRONMENT.with(|e| *e.borrow_mut() = Some(Arc::new(env)));
    }
}

/// The current environment (the default one when none is installed).
pub fn environment() -> Arc<ThemeEnvironment> {
    ENVIRONMENT.with(|e| {
        e.borrow_mut()
            .get_or_insert_with(|| Arc::new(ThemeEnvironment::default()))
            .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batocera_installation_parses_every_theme_as_batocera() {
        use DialectSetting::*;
        assert_eq!(Auto.on_installation(true), Batocera);
        assert_eq!(Auto.on_installation(false), Auto);
        assert_eq!(Auto.on_mister(true), AutoAny);
        assert_eq!(Auto.on_mister(false), Auto);
        assert_eq!(RetroPie.on_mister(true), RetroPie);
        assert_eq!(Batocera.on_mister(true), Batocera);
        assert_eq!(RetroPie.on_installation(true), RetroPie);
        assert_eq!(Batocera.on_installation(false), Batocera);
        let _lock = crate::core::test_lock::lock();
        crate::core::installation::set_batocera_for_test(true);
        let env = ThemeEnvironment::from_settings("rpi4", 1920, 1080, 1920, 1080);
        assert_eq!(env.dialect, Batocera);
        crate::core::installation::set_batocera_for_test(false);
        let env = ThemeEnvironment::from_settings("rpi4", 1920, 1080, 1920, 1080);
        assert_eq!(env.dialect, Auto);
    }

    #[test]
    fn a_worker_thread_gets_the_ui_environment() {
        // the system themes load on ThreadPool workers: their thread-local
        // environment is the UI thread's, not the default one
        let previous = environment();
        set_environment(ThemeEnvironment {
            language: "fr_FR".to_owned(),
            screen_width: 1920,
            screen_height: 1080,
            small_screen: true,
            settings: Some(Arc::new(|_: &str| None)),
            translate: Some(Arc::new(|s: &str| s.to_owned())),
            ..ThemeEnvironment::default()
        });
        let seed = EnvironmentSeed::current();
        let seen = std::thread::spawn(move || {
            let before = environment().language.clone();
            seed.install();
            let env = environment();
            (
                before,
                env.language.clone(),
                env.screen_width,
                env.small_screen,
                env.settings.is_some(),
                env.translate.is_some(),
            )
        })
        .join()
        .unwrap();
        assert_eq!(
            seen,
            (String::new(), "fr_FR".to_owned(), 1920, true, true, false)
        );
        set_environment((*previous).clone());
    }

    #[test]
    fn languages_and_region() {
        let mut env = ThemeEnvironment::default();
        assert_eq!(env.short_language(), "en");
        assert_eq!(env.language_and_region(), "en");
        assert_eq!(env.region_or_default(), "eu");
        env.language = "fr_FR".to_owned();
        env.region = "us".to_owned();
        assert_eq!(env.short_language(), "fr");
        assert_eq!(env.language_and_region(), "fr_FR");
        assert_eq!(env.region_or_default(), "us");
    }

    #[test]
    fn small_screen_uses_the_output_size() {
        assert!(!is_small_screen("", 1280, 720));
        assert!(is_small_screen("", 320, 240));
        assert!(is_small_screen("", 640, 480));
        assert!(is_small_screen("true", 1920, 1080));
        assert!(!is_small_screen("false", 320, 240));
    }

    #[test]
    fn ratios_and_boards() {
        assert_eq!(aspect_ratio(1280, 720), "16/9");
        assert_eq!(aspect_ratio(640, 480), "4/3");
        assert_eq!(aspect_ratio(640, 360), "16/9");
        assert_eq!(aspect_ratio(0, 0), "1/1");
        // Batocera's image names (`batocera.arch`) of each board
        for (model, arch) in [
            ("Raspberry Pi 5 Model B Rev 1.0\0", "bcm2712"),
            ("Raspberry Pi 500 Rev 1.0", "bcm2712"),
            ("Raspberry Pi Compute Module 5 Rev 1.0", "bcm2712"),
            ("Raspberry Pi 4 Model B Rev 1.4\0", "bcm2711"),
            ("Raspberry Pi 400 Rev 1.0", "bcm2711"),
            ("Raspberry Pi Compute Module 4 Rev 1.0", "bcm2711"),
            ("Raspberry Pi 3 Model B+", "bcm2837"),
            ("Raspberry Pi Zero 2 W Rev 1.0", "bcm2837"),
            ("Raspberry Pi 2 Model B Rev 1.1", "bcm2836"),
            ("Raspberry Pi Model B Plus Rev 1.2", "bcm2835"),
            ("Raspberry Pi Zero W Rev 1.1", "bcm2835"),
            ("Terasic DE10-Nano", ""),
        ] {
            assert_eq!(arch_from_device_tree_model(model), arch, "{model}");
        }
        assert_eq!(
            DialectSetting::from_setting("batocera"),
            DialectSetting::Batocera
        );
        assert_eq!(DialectSetting::from_setting(""), DialectSetting::Auto);
    }

    #[test]
    fn from_the_settings() {
        use crate::core::settings;
        let _lock = crate::core::test_lock::lock();
        settings::set_string("Language", "fr_FR");
        settings::set_string("ThemeColorSet", "dark");
        settings::set_bool("ShowHelpPrompts", false);
        settings::set_int("MaxVRAM", 80);
        let env = ThemeEnvironment::from_settings("mister", 640, 360, 1280, 720);
        assert_eq!(env.dialect, DialectSetting::Auto);
        assert_eq!(env.arch, "mister");
        assert!(!env.small_screen, "decided on the output size");
        assert_eq!(env.short_language(), "fr");
        assert!(!env.show_help_prompts);
        assert_eq!(env.setting("ThemeColorSet").as_deref(), Some("dark"));
        assert_eq!(env.setting("ShowHelpPrompts").as_deref(), Some("false"));
        assert_eq!(env.setting("MaxVRAM").as_deref(), Some("80"));
        assert_eq!(env.setting("NoSuchSetting"), None);
        let env = ThemeEnvironment::from_settings("mister", 640, 360, 320, 240);
        assert!(env.small_screen);
    }

    #[test]
    fn menu_font_scale_follows_the_output_or_the_setting() {
        assert_eq!(menu_font_scale("", 1920, 1080), 1.0);
        assert_eq!(menu_font_scale("", 1280, 720), 1.0);
        assert_eq!(menu_font_scale("", 1280, 719), 1.31);
        assert_eq!(menu_font_scale("", 640, 480), 1.31);
        assert_eq!(menu_font_scale("", 480, 320), 1.31);
        assert_eq!(menu_font_scale("", 320, 240), 1.5);
        assert_eq!(menu_font_scale("1.25", 1920, 1080), 1.25);
        assert_eq!(menu_font_scale("0.5", 320, 240), 0.5);
        // out of range or not a number: automatic
        assert_eq!(menu_font_scale("4", 1920, 1080), 1.0);
        assert_eq!(menu_font_scale("0", 640, 480), 1.31);
        assert_eq!(menu_font_scale("big", 1920, 1080), 1.0);

        use crate::core::settings;
        let _lock = crate::core::test_lock::lock();
        settings::set_string("MenuFontScale", "");
        // MiSTer: the 640x360 surface at 720p, then at 240p
        let env = ThemeEnvironment::from_settings("mister", 640, 360, 1280, 720);
        assert_eq!((env.output_width, env.output_height), (1280, 720));
        assert_eq!(env.menu_font_scale, 1.0);
        let env = ThemeEnvironment::from_settings("mister", 640, 360, 320, 240);
        assert_eq!(env.menu_font_scale, 1.5);
        settings::set_string("MenuFontScale", "1.1");
        let env = ThemeEnvironment::from_settings("mister", 640, 360, 320, 240);
        assert_eq!(env.menu_font_scale, 1.1);
        assert_eq!(ThemeEnvironment::default().menu_font_scale, 1.0);

        // FontScale: on a Batocera installation only (ES's sizes elsewhere)
        assert_eq!(env.font_scale, 1.0);
        crate::core::installation::set_batocera_for_test(true);
        let env = ThemeEnvironment::from_settings("rpi4", 640, 480, 640, 480);
        assert_eq!(env.font_scale, 1.31);
        let env = ThemeEnvironment::from_settings("rpi4", 1920, 1080, 1920, 1080);
        assert_eq!(env.font_scale, 1.0);
        settings::set_string("FontScale", "1.2");
        let env = ThemeEnvironment::from_settings("rpi4", 1920, 1080, 1920, 1080);
        assert_eq!(env.font_scale, 1.2);
    }

    #[test]
    fn settings_lookup() {
        let mut env = ThemeEnvironment::default();
        assert_eq!(env.setting("ThemeColorSet"), None);
        env.settings = Some(Arc::new(|name: &str| {
            (name == "ThemeColorSet").then(|| "dark".to_owned())
        }));
        assert_eq!(env.setting("ThemeColorSet").as_deref(), Some("dark"));
        assert_eq!(env.setting_or_empty("Other"), "");
    }
}
