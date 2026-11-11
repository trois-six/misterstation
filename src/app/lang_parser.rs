//! Languages and region of a game from the tags of its file name (not in
//! ES): Batocera's `LangInfo` (`LangParser.cpp`), re-implemented from its
//! behavior.
//!
//! `Super Mario Bros (USA, Europe).nes`, `Game [J].sfc`,
//! `game_e_.zip`, `Game (T+Fre).nes`: every `(...)`, `[...]` and
//! `_..._` group of the lower-cased file name is split on `_`, `,` and
//! spaces, and each word is looked up in a table of country / language
//! names. A word gives a language (`en`, `fr`, `jp`...), a region (`us`,
//! `eu`, `jp`, `wr`...), or both. A "hard" region (`usa`, `europe`,
//! `japan`, `brazil`, `korea`) wins over a soft one (`fr`, `uk`...); when
//! a name has several hard regions, the one matching the system language
//! (the `Language` setting, `fr_FR`) is kept. `T-` (a translation
//! replacing the original language) clears the languages found so far.
//!
//! Systems with no tag fall back to per-system defaults: Japanese systems
//! (`pc88`, `pc98`, `pcenginecd`, `pcfx`, `satellaview`, `sg1000`,
//! `sufami`, `wswan`, `wswanc`, `x68000`), arcade sets (a `j.zip` name is
//! Japanese, else `us` / `en`), `thomson` (French); any other game gets
//! the language `en`.
//!
//! Arcade and Neo Geo sets are short names: the MAME real name is parsed
//! instead when it has a `(` (`Street Fighter II (World 910522)`).
//!
//! Cost: a few string scans per name, nothing allocated besides the
//! result; computed only when a feature asks for a game's languages
//! ([`crate::app::file_data::FileData::detect_language_and_region`]).
//!
//! Differences from Batocera:
//! * the languages keep the order they were found in (Batocera's
//!   `unordered_set` gives an unspecified order, so `getLanguageString`
//!   differed between builds);
//! * the Japanese system defaults compare the system name with each name of
//!   the list (Batocera searched the name in the `|`-joined list, so `pc`,
//!   `sg`, `pcengine` or an empty name also matched).

use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;
use crate::core::utils::file_system_util;
use crate::core::{mame_names, system_conf};

/// One row of the table: the words, then the language and region they
/// give (empty when none).
struct LangData {
    words: &'static [&'static str],
    lang: &'static str,
    region: &'static str,
}

const fn ld(words: &'static [&'static str], lang: &'static str, region: &'static str) -> LangData {
    LangData {
        words,
        lang,
        region,
    }
}

/// The words of the file name tags, in Batocera's order (the order decides
/// which region a word of several rows gives, and the system region).
const LANG_DATAS: &[LangData] = &[
    ld(&["usa", "us", "u"], "en", "us"),
    ld(&["europe", "eu", "e", "ue", "euro"], "", "eu"),
    ld(&["w", "wor", "world"], "en", "wr"),
    ld(&["uk", "gb"], "en", "eu"),
    ld(&["es", "spain", "s"], "es", "eu"),
    ld(&["fr", "france", "fre", "french", "f"], "fr", "eu"),
    ld(&["de", "germany", "d"], "de", "eu"),
    ld(&["it", "italy", "i"], "it", "eu"),
    ld(&["nl", "netherlands"], "nl", "eu"),
    ld(&["gr", "greece"], "gr", "eu"),
    ld(&["no"], "no", "eu"),
    ld(&["sw", "sweden", "se"], "sw", "eu"),
    ld(&["pt", "portugal"], "pt", "eu"),
    ld(&["pl", "poland"], "pl", "eu"),
    ld(&["en"], "en", ""),
    ld(&["jp", "japan", "ja", "j"], "jp", "jp"),
    ld(&["br", "brazil"], "br", "br"),
    ld(&["ru", "r"], "ru", "ru"),
    ld(&["kr", "korea", "k"], "kr", "kr"),
    ld(
        &["cn", "china", "hong", "kong", "ch", "hk", "as", "tw"],
        "cn",
        "cn",
    ),
    ld(&["canada", "ca", "c", "fc"], "fr", "wr"),
    ld(&["in", "ìndia"], "in", "in"),
];

/// The words naming a region that wins over the others.
const HARD_REGIONS: &[&str] = &[
    "usa", "us", "europe", "eu", "brazil", "br", "japan", "jp", "kr", "korea",
];

/// Systems whose games are Japanese unless tagged otherwise.
const JAPAN_DEFAULTS: &[&str] = &[
    "pc88",
    "pc98",
    "pcenginecd",
    "pcfx",
    "satellaview",
    "sg1000",
    "sufami",
    "wswan",
    "wswanc",
    "x68000",
];

/// What the parser needs to know of the game's system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemInfo<'a> {
    pub name: &'a str,
    pub arcade: bool,
    pub neogeo: bool,
}

impl<'a> SystemInfo<'a> {
    /// The information of `system`.
    pub fn of(system: &'a SystemData) -> Self {
        Self {
            name: system.get_name(),
            arcade: system.has_platform_id(PlatformId::Arcade),
            neogeo: system.has_platform_id(PlatformId::Neogeo),
        }
    }
}

/// `LangInfo`: the languages and region found in a file name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LangInfo {
    pub region: String,
    /// Language codes, each once, in the order they were found.
    pub languages: Vec<&'static str>,
    hard_region: bool,
}

/// The system language and region of a `Language` value (`fr_FR` gives
/// `fr` and `eu`); `en` and no region without a `_`.
fn system_lang_and_region(locale: &str) -> (String, String) {
    let Some(divider) = locale.find('_') else {
        return ("en".to_owned(), String::new());
    };
    let lang = locale[..divider].to_lowercase();
    let mut region = locale[divider + 1..].to_lowercase();
    // the last row naming it gives the region
    for data in LANG_DATAS {
        if data.words.contains(&region.as_str()) {
            region = data.region.to_owned();
        }
    }
    (lang, region)
}

/// The non-empty strings between `start` and the next `end`
/// (`extractStrings`).
fn extract_strings(s: &str, start: char, end: char) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        loop {
            let open = rest.find(start)?;
            let after = &rest[open + start.len_utf8()..];
            let close = after.find(end)?;
            let value = &after[..close];
            rest = &after[close + end.len_utf8()..];
            if !value.is_empty() {
                return Some(value);
            }
        }
    })
}

impl LangInfo {
    /// `getLanguageString()`: the languages joined with `,`.
    pub fn get_language_string(&self) -> String {
        self.languages.join(",")
    }

    /// `empty()`.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.region.is_empty() && self.languages.is_empty()
    }

    fn insert_language(&mut self, lang: &'static str) {
        if !self.languages.contains(&lang) {
            self.languages.push(lang);
        }
    }

    /// `extractLang(val)`: the words of one tag group.
    fn extract_lang(&mut self, val: &str, system_lang: &str, system_region: &str) {
        for word in val.split(['_', ',', ' ']) {
            let clear_lang = word.contains("t-");
            let word = word.replace("t+", "").replace("t-", "");

            for data in LANG_DATAS {
                if !data.words.contains(&word.as_str()) {
                    continue;
                }

                if !data.lang.is_empty() {
                    if clear_lang {
                        self.languages.clear();
                    }
                    self.insert_language(data.lang);
                }

                if data.region.is_empty() {
                    continue;
                }
                let new_hard_region = HARD_REGIONS.contains(&word.as_str());
                if !self.hard_region {
                    self.region = data.region.to_owned();
                    self.hard_region = new_hard_region;
                } else if new_hard_region && self.region != system_region {
                    if data.region == system_region || data.lang == system_lang {
                        self.region = data.region.to_owned();
                    } else if data.lang.is_empty() && data.region == "eu" {
                        // "europe" when the system language is a European one
                        if LANG_DATAS
                            .iter()
                            .any(|other| other.region == "eu" && other.lang == system_lang)
                        {
                            self.region = "eu".to_owned();
                        }
                    }
                }
            }
        }
    }

    /// `LangInfo::parse(rom, system)` with the system language read from
    /// the settings.
    pub fn parse(rom: &str, system: Option<&SystemData>) -> Self {
        let locale = system_conf::get("system.language");
        Self::parse_with(rom, system.map(SystemInfo::of), &locale)
    }

    /// `LangInfo::parse(rom, system)` for the system language `locale`
    /// (`fr_FR`).
    pub fn parse_with(rom: &str, system: Option<SystemInfo<'_>>, locale: &str) -> Self {
        let mut info = Self::default();
        if rom.is_empty() {
            return info;
        }

        let mut file_name = file_system_util::get_file_name(rom).to_lowercase();
        let japanese_set = file_name.contains("j.zip");

        if let Some(sys) = system
            && (sys.arcade || sys.neogeo)
            && !japanese_set
        {
            let real_name = mame_names::get_real_name(&file_system_util::get_stem(rom));
            if real_name.contains('(') {
                file_name = real_name.to_lowercase();
            }
        }

        let (system_lang, system_region) = system_lang_and_region(locale);
        for (start, end) in [('(', ')'), ('[', ']'), ('_', '_')] {
            for group in extract_strings(&file_name, start, end) {
                info.extract_lang(group, &system_lang, &system_region);
            }
        }

        if let Some(sys) = system {
            let japan_default = JAPAN_DEFAULTS.contains(&sys.name);

            if info.region.is_empty() {
                if japan_default {
                    info.region = "jp".to_owned();
                } else if sys.arcade {
                    info.region = if japanese_set { "jp" } else { "us" }.to_owned();
                } else if sys.name == "thomson" {
                    info.region = "eu".to_owned();
                }
            }

            if info.languages.is_empty() {
                info.insert_language(if japan_default {
                    "jp"
                } else if sys.name == "thomson" {
                    "fr"
                } else if sys.arcade && japanese_set {
                    "jp"
                } else {
                    "en"
                });
            }
        }

        info
    }
}

/// `LangInfo::getFlag(lang, region)`: the flag to show for a game's
/// languages (`"en,fr"`) and region, with the system language read from
/// the settings.
pub fn get_flag(lang: &str, region: &str) -> String {
    get_flag_with(lang, region, &system_conf::get("system.language"))
}

/// [`get_flag`] for the system language `locale`.
pub fn get_flag_with(lang: &str, region: &str, locale: &str) -> String {
    if lang.is_empty() && region.is_empty() {
        return "us".to_owned();
    }

    let locale = if locale.is_empty() {
        "en".to_owned()
    } else {
        match locale.find('_') {
            Some(divider) => locale[..divider].to_lowercase(),
            None => locale.to_owned(),
        }
    };

    // Port bug fixed: Batocera's `split` gives no language for an empty
    // `lang` (Rust's gives one empty one, so a game with only a region
    // got the empty flag code: no `md_flag` image)
    let langs: Vec<&str> = if lang.is_empty() {
        Vec::new()
    } else {
        lang.split(',').collect()
    };
    if locale != "en" && langs.contains(&locale.as_str()) {
        return locale;
    }

    if !langs.is_empty() && region.is_empty() && langs[0] == "en" {
        return "us".to_owned();
    } else if langs.len() == 1 && lang != "en" {
        return lang.to_owned();
    }

    if region == "eu" && langs.len() == 1 && langs.contains(&"en") {
        return "uk".to_owned();
    }

    if region == "jp" && langs.len() == 1 && lang != "jp" {
        if lang == "en" {
            return "us".to_owned();
        }
        return lang.to_owned();
    }

    if !region.is_empty() {
        return region.to_owned();
    }

    "eu".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(name: &str) -> Option<SystemInfo<'_>> {
        Some(SystemInfo {
            name,
            arcade: false,
            neogeo: false,
        })
    }

    fn parse(rom: &str, system: Option<SystemInfo<'_>>, locale: &str) -> (String, String) {
        let info = LangInfo::parse_with(rom, system, locale);
        (info.get_language_string(), info.region)
    }

    #[test]
    fn tags_give_languages_and_regions() {
        let p = |rom| parse(rom, sys("snes"), "en_US");
        assert_eq!(p("/r/Mario (USA).sfc"), ("en".into(), "us".into()));
        assert_eq!(p("/r/Mario (Europe).sfc"), ("en".into(), "eu".into()));
        assert_eq!(p("/r/Mario (Japan).sfc"), ("jp".into(), "jp".into()));
        assert_eq!(p("/r/Mario [J].sfc"), ("jp".into(), "jp".into()));
        assert_eq!(p("/r/mario_e_.zip"), ("en".into(), "eu".into()));
        assert_eq!(p("/r/Mario (Fr,De).sfc"), ("fr,de".into(), "eu".into()));
        assert_eq!(p("/r/Mario (World).sfc"), ("en".into(), "wr".into()));
        assert_eq!(p("/r/Mario (Brazil).sfc"), ("br".into(), "br".into()));
        assert_eq!(p("/r/Mario.sfc"), ("en".into(), String::new()));
        // no system: no defaults
        assert_eq!(
            parse("/r/Mario.sfc", None, "en_US"),
            (String::new(), String::new())
        );
        assert!(LangInfo::parse_with("", sys("snes"), "en_US").is_empty());
    }

    #[test]
    fn hard_regions_win_and_the_system_region_breaks_ties() {
        // a soft region is replaced by a hard one, not the other way
        assert_eq!(
            parse("/r/G (Fr) (USA).nes", sys("nes"), "en_US"),
            ("fr,en".into(), "us".into())
        );
        assert_eq!(
            parse("/r/G (USA) (Fr).nes", sys("nes"), "en_US"),
            ("en,fr".into(), "us".into())
        );
        // two hard regions: the system's own wins
        assert_eq!(parse("/r/G (USA, Europe).nes", sys("nes"), "en_US").1, "us");
        assert_eq!(parse("/r/G (USA, Europe).nes", sys("nes"), "fr_FR").1, "eu");
        assert_eq!(parse("/r/G (Japan, USA).nes", sys("nes"), "en_US").1, "us");
        assert_eq!(parse("/r/G (USA, Japan).nes", sys("nes"), "en_US").1, "us");
        // "europe" for a European language whose region is not tagged
        assert_eq!(parse("/r/G (USA, Europe).nes", sys("nes"), "de_AT").1, "eu");
        assert_eq!(parse("/r/G (USA, Europe).nes", sys("nes"), "ja_JP").1, "us");
    }

    #[test]
    fn translations_replace_the_language() {
        assert_eq!(
            parse("/r/G (Japan) [T+Fre].nes", sys("nes"), "en_US"),
            ("jp,fr".into(), "jp".into())
        );
        assert_eq!(
            parse("/r/G (Japan) [T-Fre].nes", sys("nes"), "en_US"),
            ("fr".into(), "jp".into())
        );
    }

    #[test]
    fn system_defaults() {
        // the MAME names are process-wide
        let _lock = crate::core::test_lock::lock();
        assert_eq!(
            parse("/r/game.d88", sys("pc88"), "en_US"),
            ("jp".into(), "jp".into())
        );
        assert_eq!(
            parse("/r/game.k7", sys("thomson"), "en_US"),
            ("fr".into(), "eu".into())
        );
        // the list is matched by name, not searched as a string
        assert_eq!(
            parse("/r/game.pce", sys("pc"), "en_US"),
            ("en".into(), String::new())
        );
        let arcade = |name| {
            Some(SystemInfo {
                name,
                arcade: true,
                neogeo: false,
            })
        };
        assert_eq!(
            parse("/r/sf2j.zip", arcade("mame"), "en_US"),
            ("jp".into(), "jp".into())
        );
        assert_eq!(
            parse("/r/unknownset.zip", arcade("mame"), "en_US"),
            ("en".into(), "us".into())
        );
    }

    #[test]
    fn system_language_and_region() {
        assert_eq!(system_lang_and_region("fr_FR"), ("fr".into(), "eu".into()));
        assert_eq!(system_lang_and_region("en_US"), ("en".into(), "us".into()));
        assert_eq!(system_lang_and_region("en_GB"), ("en".into(), "eu".into()));
        assert_eq!(system_lang_and_region("pt_BR"), ("pt".into(), "br".into()));
        assert_eq!(system_lang_and_region("en"), ("en".into(), String::new()));
    }

    #[test]
    fn extracted_groups() {
        let v: Vec<_> = extract_strings("a (b) () (c) (d", '(', ')').collect();
        assert_eq!(v, ["b", "c"]);
        let v: Vec<_> = extract_strings("x_e_y_j_", '_', '_').collect();
        assert_eq!(v, ["e", "j"]);
    }

    #[test]
    fn flags() {
        assert_eq!(get_flag_with("", "", "fr_FR"), "us");
        // a region alone (scraped gamelists: `<region>jp</region>`)
        assert_eq!(get_flag_with("", "jp", "fr_FR"), "jp");
        assert_eq!(get_flag_with("", "eu", "en_US"), "eu");
        assert_eq!(get_flag_with("en,fr", "eu", "fr_FR"), "fr");
        assert_eq!(get_flag_with("en,fr", "", "en_US"), "us");
        assert_eq!(get_flag_with("de", "eu", "en_US"), "de");
        assert_eq!(get_flag_with("en", "eu", "en_US"), "uk");
        assert_eq!(get_flag_with("en", "jp", "en_US"), "us");
        assert_eq!(get_flag_with("jp", "jp", "en_US"), "jp");
        assert_eq!(get_flag_with("fr,de", "eu", "en_US"), "eu");
        assert_eq!(get_flag_with("fr,de", "", "en_US"), "eu");
        assert_eq!(get_flag_with("fr,de", "wr", ""), "wr");
    }
}
