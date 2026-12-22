//! Batocera's translations of the texts of `controlcenter.xml`: the
//! compiled gettext catalog its control center ships, read when a card is
//! made.

use std::collections::HashMap;
use std::path::Path;

use crate::core::locale;

const FOLDER: &str = "/usr/share/locale";
const FILE: &str = "LC_MESSAGES/controlcenter.mo";
const MAGIC: u32 = 0x9504_12DE;

#[derive(Debug, Default)]
pub struct Catalog(HashMap<String, String>);

/// The strings of a compiled catalog (`msgfmt`'s format); `None` when it
/// is not one.
fn parse(data: &[u8]) -> Option<HashMap<String, String>> {
    let bytes = |at: usize| data.get(at..at.checked_add(4)?)?.try_into().ok();
    let little = u32::from_le_bytes(bytes(0)?) == MAGIC;
    if !little && u32::from_be_bytes(bytes(0)?) != MAGIC {
        return None;
    }
    let number = |at: usize| {
        let b = bytes(at)?;
        let n = if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        };
        usize::try_from(n).ok()
    };
    let text = |table: usize, i: usize| {
        let entry = table.checked_add(i.checked_mul(8)?)?;
        let (len, at) = (number(entry)?, number(entry.checked_add(4)?)?);
        let text = data.get(at..at.checked_add(len)?)?;
        std::str::from_utf8(text).ok()
    };
    let (count, ids, translations) = (number(8)?, number(12)?, number(16)?);
    // (each string takes 16 bytes of tables)
    let strings = (0..count.min(data.len() / 16)).filter_map(|i| {
        let (id, translation) = (text(ids, i)?, text(translations, i)?);
        (!id.is_empty() && !translation.is_empty()).then(|| (id.to_owned(), translation.to_owned()))
    });
    Some(strings.collect())
}

impl Catalog {
    /// The catalog of the interface's language; empty in English, or when
    /// there is none.
    #[must_use]
    pub fn load() -> Self {
        match locale::current_language() {
            Some(language) if !cfg!(test) => Self::load_from(Path::new(FOLDER), language),
            _ => Self::default(),
        }
    }

    fn load_from(folder: &Path, language: &str) -> Self {
        let short = language.split('_').next().unwrap_or(language);
        let found = [language, short].into_iter().find_map(|name| {
            let data = std::fs::read(folder.join(name).join(FILE)).ok()?;
            parse(&data)
        });
        Self(found.unwrap_or_default())
    }

    #[must_use]
    pub fn translate(&self, text: &str) -> String {
        self.0.get(text).map_or(text, String::as_str).to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A catalog as `msgfmt` writes it.
    fn compiled(strings: &[(&str, &str)], order: fn(u32) -> [u8; 4]) -> Vec<u8> {
        let n = u32::try_from(strings.len()).unwrap();
        let mut at = 28 + 16 * n;
        let mut tables = [Vec::new(), Vec::new()];
        let mut texts = Vec::new();
        for (table, side) in [0, 1].into_iter().enumerate() {
            for pair in strings {
                let text = if side == 0 { pair.0 } else { pair.1 };
                let len = u32::try_from(text.len()).unwrap();
                tables[table].extend(order(len));
                tables[table].extend(order(at));
                texts.extend(text.as_bytes());
                texts.push(0);
                at += len + 1;
            }
        }
        let head = [MAGIC, 0, n, 28, 28 + 8 * n, 0, 0];
        let mut data: Vec<u8> = head.into_iter().flat_map(order).collect();
        data.extend(tables.concat());
        data.extend(texts);
        data
    }

    #[test]
    fn a_compiled_catalog_translates() {
        let strings = [("", "Language: fr"), ("Game", "Jeu"), ("Save", "Écrire")];
        for order in [u32::to_le_bytes, u32::to_be_bytes] {
            let map = parse(&compiled(&strings, order)).unwrap();
            assert_eq!(map.len(), 2);
            assert_eq!(map["Save"], "Écrire");
        }
    }

    #[test]
    fn a_broken_catalog_is_harmless() {
        let good = compiled(&[("Game", "Jeu")], u32::to_le_bytes);
        for end in 0..good.len() {
            let _ = parse(&good[..end]);
        }
        assert!(parse(b"not a catalog").is_none());
        let mut huge = good;
        huge[8..12].copy_from_slice(&[0xFF; 4]);
        assert!(parse(&huge).is_some());
    }

    #[test]
    fn the_language_or_its_short_name_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fr").join(FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, compiled(&[("Game", "Jeu")], u32::to_le_bytes)).unwrap();
        assert_eq!(
            Catalog::load_from(dir.path(), "fr_FR").translate("Game"),
            "Jeu"
        );
        assert_eq!(
            Catalog::load_from(dir.path(), "de_DE").translate("Game"),
            "Game"
        );
    }
}
