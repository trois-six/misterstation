//! The regulatory countries of the WI-FI COUNTRY list (Batocera's
//! `getCountryCodes`): ISO 3166-1 alpha-2 codes and English names, sorted
//! by name, from the time zone database's `iso3166.tab` (public domain).
//! About 6 KB of read-only data; the list is built only when the network
//! menu shows the Wi-Fi rows. The names are translated in the UI's
//! language (the catalogs list them) and then sorted again.

use std::cmp::Ordering;

use crate::core::locale::{self, n_, tr};
use crate::core::utils::string_util;

/// `(code, name)`, sorted by English name.
pub(crate) const COUNTRIES: &[(&str, &str)] = &[
    ("AF", n_("Afghanistan")),
    ("AL", n_("Albania")),
    ("DZ", n_("Algeria")),
    ("AD", n_("Andorra")),
    ("AO", n_("Angola")),
    ("AI", n_("Anguilla")),
    ("AQ", n_("Antarctica")),
    ("AG", n_("Antigua & Barbuda")),
    ("AR", n_("Argentina")),
    ("AM", n_("Armenia")),
    ("AW", n_("Aruba")),
    ("AU", n_("Australia")),
    ("AT", n_("Austria")),
    ("AZ", n_("Azerbaijan")),
    ("BS", n_("Bahamas")),
    ("BH", n_("Bahrain")),
    ("BD", n_("Bangladesh")),
    ("BB", n_("Barbados")),
    ("BY", n_("Belarus")),
    ("BE", n_("Belgium")),
    ("BZ", n_("Belize")),
    ("BJ", n_("Benin")),
    ("BM", n_("Bermuda")),
    ("BT", n_("Bhutan")),
    ("BO", n_("Bolivia")),
    ("BA", n_("Bosnia & Herzegovina")),
    ("BW", n_("Botswana")),
    ("BV", n_("Bouvet Island")),
    ("BR", n_("Brazil")),
    ("GB", n_("Britain (UK)")),
    ("IO", n_("British Indian Ocean Territory")),
    ("BN", n_("Brunei")),
    ("BG", n_("Bulgaria")),
    ("BF", n_("Burkina Faso")),
    ("BI", n_("Burundi")),
    ("KH", n_("Cambodia")),
    ("CM", n_("Cameroon")),
    ("CA", n_("Canada")),
    ("CV", n_("Cape Verde")),
    ("BQ", n_("Caribbean NL")),
    ("KY", n_("Cayman Islands")),
    ("CF", n_("Central African Rep.")),
    ("TD", n_("Chad")),
    ("CL", n_("Chile")),
    ("CN", n_("China")),
    ("CX", n_("Christmas Island")),
    ("CC", n_("Cocos (Keeling) Islands")),
    ("CO", n_("Colombia")),
    ("KM", n_("Comoros")),
    ("CD", n_("Congo (Dem. Rep.)")),
    ("CG", n_("Congo (Rep.)")),
    ("CK", n_("Cook Islands")),
    ("CR", n_("Costa Rica")),
    ("HR", n_("Croatia")),
    ("CU", n_("Cuba")),
    ("CW", n_("Curaçao")),
    ("CY", n_("Cyprus")),
    ("CZ", n_("Czech Republic")),
    ("CI", n_("Côte d’Ivoire")),
    ("DK", n_("Denmark")),
    ("DJ", n_("Djibouti")),
    ("DM", n_("Dominica")),
    ("DO", n_("Dominican Republic")),
    ("TL", n_("East Timor")),
    ("EC", n_("Ecuador")),
    ("EG", n_("Egypt")),
    ("SV", n_("El Salvador")),
    ("GQ", n_("Equatorial Guinea")),
    ("ER", n_("Eritrea")),
    ("EE", n_("Estonia")),
    ("SZ", n_("Eswatini (Swaziland)")),
    ("ET", n_("Ethiopia")),
    ("FK", n_("Falkland Islands")),
    ("FO", n_("Faroe Islands")),
    ("FJ", n_("Fiji")),
    ("FI", n_("Finland")),
    ("FR", n_("France")),
    ("GF", n_("French Guiana")),
    ("PF", n_("French Polynesia")),
    ("TF", n_("French S. Terr.")),
    ("GA", n_("Gabon")),
    ("GM", n_("Gambia")),
    ("GE", n_("Georgia")),
    ("DE", n_("Germany")),
    ("GH", n_("Ghana")),
    ("GI", n_("Gibraltar")),
    ("GR", n_("Greece")),
    ("GL", n_("Greenland")),
    ("GD", n_("Grenada")),
    ("GP", n_("Guadeloupe")),
    ("GU", n_("Guam")),
    ("GT", n_("Guatemala")),
    ("GG", n_("Guernsey")),
    ("GN", n_("Guinea")),
    ("GW", n_("Guinea-Bissau")),
    ("GY", n_("Guyana")),
    ("HT", n_("Haiti")),
    ("HM", n_("Heard Island & McDonald Islands")),
    ("HN", n_("Honduras")),
    ("HK", n_("Hong Kong")),
    ("HU", n_("Hungary")),
    ("IS", n_("Iceland")),
    ("IN", n_("India")),
    ("ID", n_("Indonesia")),
    ("IR", n_("Iran")),
    ("IQ", n_("Iraq")),
    ("IE", n_("Ireland")),
    ("IM", n_("Isle of Man")),
    ("IL", n_("Israel")),
    ("IT", n_("Italy")),
    ("JM", n_("Jamaica")),
    ("JP", n_("Japan")),
    ("JE", n_("Jersey")),
    ("JO", n_("Jordan")),
    ("KZ", n_("Kazakhstan")),
    ("KE", n_("Kenya")),
    ("KI", n_("Kiribati")),
    ("KP", n_("Korea (North)")),
    ("KR", n_("Korea (South)")),
    ("KW", n_("Kuwait")),
    ("KG", n_("Kyrgyzstan")),
    ("LA", n_("Laos")),
    ("LV", n_("Latvia")),
    ("LB", n_("Lebanon")),
    ("LS", n_("Lesotho")),
    ("LR", n_("Liberia")),
    ("LY", n_("Libya")),
    ("LI", n_("Liechtenstein")),
    ("LT", n_("Lithuania")),
    ("LU", n_("Luxembourg")),
    ("MO", n_("Macau")),
    ("MG", n_("Madagascar")),
    ("MW", n_("Malawi")),
    ("MY", n_("Malaysia")),
    ("MV", n_("Maldives")),
    ("ML", n_("Mali")),
    ("MT", n_("Malta")),
    ("MH", n_("Marshall Islands")),
    ("MQ", n_("Martinique")),
    ("MR", n_("Mauritania")),
    ("MU", n_("Mauritius")),
    ("YT", n_("Mayotte")),
    ("MX", n_("Mexico")),
    ("FM", n_("Micronesia")),
    ("MD", n_("Moldova")),
    ("MC", n_("Monaco")),
    ("MN", n_("Mongolia")),
    ("ME", n_("Montenegro")),
    ("MS", n_("Montserrat")),
    ("MA", n_("Morocco")),
    ("MZ", n_("Mozambique")),
    ("MM", n_("Myanmar (Burma)")),
    ("NA", n_("Namibia")),
    ("NR", n_("Nauru")),
    ("NP", n_("Nepal")),
    ("NL", n_("Netherlands")),
    ("NC", n_("New Caledonia")),
    ("NZ", n_("New Zealand")),
    ("NI", n_("Nicaragua")),
    ("NE", n_("Niger")),
    ("NG", n_("Nigeria")),
    ("NU", n_("Niue")),
    ("NF", n_("Norfolk Island")),
    ("MK", n_("North Macedonia")),
    ("MP", n_("Northern Mariana Islands")),
    ("NO", n_("Norway")),
    ("OM", n_("Oman")),
    ("PK", n_("Pakistan")),
    ("PW", n_("Palau")),
    ("PS", n_("Palestine")),
    ("PA", n_("Panama")),
    ("PG", n_("Papua New Guinea")),
    ("PY", n_("Paraguay")),
    ("PE", n_("Peru")),
    ("PH", n_("Philippines")),
    ("PN", n_("Pitcairn")),
    ("PL", n_("Poland")),
    ("PT", n_("Portugal")),
    ("PR", n_("Puerto Rico")),
    ("QA", n_("Qatar")),
    ("RO", n_("Romania")),
    ("RU", n_("Russia")),
    ("RW", n_("Rwanda")),
    ("RE", n_("Réunion")),
    ("AS", n_("Samoa (American)")),
    ("WS", n_("Samoa (western)")),
    ("SM", n_("San Marino")),
    ("ST", n_("Sao Tome & Principe")),
    ("SA", n_("Saudi Arabia")),
    ("SN", n_("Senegal")),
    ("RS", n_("Serbia")),
    ("SC", n_("Seychelles")),
    ("SL", n_("Sierra Leone")),
    ("SG", n_("Singapore")),
    ("SK", n_("Slovakia")),
    ("SI", n_("Slovenia")),
    ("SB", n_("Solomon Islands")),
    ("SO", n_("Somalia")),
    ("ZA", n_("South Africa")),
    ("GS", n_("South Georgia & the South Sandwich Islands")),
    ("SS", n_("South Sudan")),
    ("ES", n_("Spain")),
    ("LK", n_("Sri Lanka")),
    ("BL", n_("St Barthelemy")),
    ("SH", n_("St Helena")),
    ("KN", n_("St Kitts & Nevis")),
    ("LC", n_("St Lucia")),
    ("SX", n_("St Maarten (Dutch)")),
    ("MF", n_("St Martin (French)")),
    ("PM", n_("St Pierre & Miquelon")),
    ("VC", n_("St Vincent")),
    ("SD", n_("Sudan")),
    ("SR", n_("Suriname")),
    ("SJ", n_("Svalbard & Jan Mayen")),
    ("SE", n_("Sweden")),
    ("CH", n_("Switzerland")),
    ("SY", n_("Syria")),
    ("TW", n_("Taiwan")),
    ("TJ", n_("Tajikistan")),
    ("TZ", n_("Tanzania")),
    ("TH", n_("Thailand")),
    ("TG", n_("Togo")),
    ("TK", n_("Tokelau")),
    ("TO", n_("Tonga")),
    ("TT", n_("Trinidad & Tobago")),
    ("TN", n_("Tunisia")),
    ("TR", n_("Turkey")),
    ("TM", n_("Turkmenistan")),
    ("TC", n_("Turks & Caicos Is")),
    ("TV", n_("Tuvalu")),
    ("UG", n_("Uganda")),
    ("UA", n_("Ukraine")),
    ("AE", n_("United Arab Emirates")),
    ("US", n_("United States")),
    ("UY", n_("Uruguay")),
    ("UM", n_("US minor outlying islands")),
    ("UZ", n_("Uzbekistan")),
    ("VU", n_("Vanuatu")),
    ("VA", n_("Vatican City")),
    ("VE", n_("Venezuela")),
    ("VN", n_("Vietnam")),
    ("VG", n_("Virgin Islands (UK)")),
    ("VI", n_("Virgin Islands (US)")),
    ("WF", n_("Wallis & Futuna")),
    ("EH", n_("Western Sahara")),
    ("YE", n_("Yemen")),
    ("ZM", n_("Zambia")),
    ("ZW", n_("Zimbabwe")),
    ("AX", n_("Åland Islands")),
];

/// The base letters of U+00C0 to U+017F (Latin-1 and Latin Extended-A),
/// so accented names sort with their letter (`Égypte` among the E).
const LATIN_BASE: &[u8; 192] = b"AAAAAAACEEEEIIIIDNOOOOOxOUUUUYTsaaaaaaaceeeeiiiidnooooo/ouuuuyty\
AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIiIiJjKkkLlLlLlLlLlNnNnNnnNnOoOoOoOoRrRrRrSsSsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZzs";

/// A character with its Latin accent removed.
fn base_letter(c: char) -> char {
    match (c as u32).checked_sub(0xC0) {
        Some(i) if (i as usize) < LATIN_BASE.len() => LATIN_BASE[i as usize] as char,
        _ => c,
    }
}

/// Compares two country names ignoring case and Latin accents (code
/// point order otherwise: alphabetical in Cyrillic, Hangul and kana).
fn compare_names(a: &str, b: &str) -> Ordering {
    let fold = |s: &str| -> String { s.chars().map(base_letter).collect() };
    string_util::compare_ignore_case(&fold(a), &fold(b)).then_with(|| a.cmp(b))
}

/// The WI-FI COUNTRY choices: `(name, code)` in the UI's language, sorted
/// by name; [`COUNTRIES`]' order in English.
pub(crate) fn choices() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = COUNTRIES
        .iter()
        .map(|(code, name)| (tr(name).to_owned(), (*code).to_owned()))
        .collect();
    if locale::current_language().is_some() {
        list.sort_by(|a, b| compare_names(&a.0, &b.0));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::wpa::normalize_country;

    #[test]
    fn translated_names_sort_by_their_letter() {
        assert_eq!(compare_names("Égypte", "Espagne"), Ordering::Less);
        assert_eq!(compare_names("Équateur", "Érythrée"), Ordering::Less);
        assert_eq!(compare_names("Zambie", "Égypte"), Ordering::Greater);
        assert_eq!(compare_names("Österreich", "Oman"), Ordering::Greater);
        assert_eq!(compare_names("Россия", "Австрия"), Ordering::Greater);
        assert_eq!(base_letter('ſ'), 's');
        assert_eq!(base_letter('ż'), 'z');
        assert_eq!(base_letter('ж'), 'ж');
        // English keeps the table's order
        let english = choices();
        assert_eq!(english.len(), COUNTRIES.len());
        assert_eq!(english[0], ("Afghanistan".to_owned(), "AF".to_owned()));

        // translated names are sorted again
        let po = "msgid \"\"\nmsgstr \"\"\n\"Plural-Forms: nplurals=2; plural=(n > 1);\\n\"\n\n\
                  msgid \"Germany\"\nmsgstr \"Allemagne\"\n\n\
                  msgid \"Egypt\"\nmsgstr \"Égypte\"\n\n\
                  msgid \"Spain\"\nmsgstr \"Espagne\"\n";
        locale::set_catalog(Some(Box::leak(Box::new(locale::Catalog::parse("fr", po)))));
        let french = choices();
        locale::set_catalog(None);
        let at = |code: &str| french.iter().position(|(_, c)| c == code).unwrap();
        assert_eq!(french[at("DE")].0, "Allemagne");
        assert_eq!(at("DE"), at("DZ") + 1, "Allemagne after Algeria");
        assert_eq!(at("AX"), 1, "Åland among the A");
        assert!(at("EG") < at("ES"));
        assert!(at("EC") < at("EG"), "Ecuador before Égypte");
        assert_eq!(french.len(), COUNTRIES.len());
    }

    #[test]
    fn every_code_is_one_the_daemon_accepts() {
        assert!(COUNTRIES.len() > 240);
        for (code, name) in COUNTRIES {
            assert_eq!(normalize_country(code).as_deref(), Some(*code), "{name}");
        }
        assert!(COUNTRIES.contains(&("FR", "France")));
        let names: Vec<String> = COUNTRIES.iter().map(|(_, n)| n.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }
}
