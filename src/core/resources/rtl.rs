//! Right-to-left text (Batocera's `Font::processRTLText`, feature T3).
//!
//! With an Arabic or Hebrew UI language, each line of a text is shaped
//! (Arabic letters take their isolated, initial, medial or final
//! presentation form, lam-alef its ligature) and reordered into display
//! order by the Unicode bidirectional algorithm (the `unicode-bidi`
//! crate; FriBidi's `fribidi_log2vis` in Batocera), with the paragraph
//! direction taken from the first strong character (FriBidi's
//! `FRIBIDI_PAR_ON`) and the mirrored brackets of right-to-left runs
//! swapped. Text without right-to-left characters is returned as is, so a
//! Latin game name keeps its order and costs one scan.
//!
//! The fonts render code points one by one (no HarfBuzz), so the shaping
//! maps to the presentation forms the bundled Arabic font has.

use std::borrow::Cow;

use unicode_bidi::ParagraphBidiInfo;

/// Whether `c` is written right to left (Hebrew, Arabic and their
/// presentation forms).
pub fn is_rtl_char(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

/// Whether `text` has a right-to-left character.
pub fn has_rtl(text: &str) -> bool {
    text.chars().any(is_rtl_char)
}

/// The display form of `text`: each line shaped and reordered (see the
/// module documentation); `text` itself when it has no right-to-left
/// character.
pub fn visual(text: &str) -> Cow<'_, str> {
    if !has_rtl(text) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if has_rtl(line) {
            visual_line(&shape(line), &mut out);
        } else {
            out.push_str(line);
        }
    }
    Cow::Owned(out)
}

/// One line in display order.
fn visual_line(line: &str, out: &mut String) {
    let info = ParagraphBidiInfo::new(line, None);
    if !info.has_rtl() {
        out.push_str(line);
        return;
    }
    let (levels, runs) = info.visual_runs(0..line.len());
    for run in runs {
        let text = &line[run.clone()];
        if levels[run.start].is_rtl() {
            out.extend(text.chars().rev().map(mirror));
        } else {
            out.push_str(text);
        }
    }
}

/// The mirrored glyph of a bracket in a right-to-left run.
fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        _ => c,
    }
}

/// How an Arabic letter joins its neighbors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Joining {
    /// Joins on both sides (beh, seen...): four forms.
    Dual,
    /// Joins its previous letter only (alef, dal, reh, waw...): two forms.
    Right,
    /// Tatweel: joins both sides, has no forms.
    Causing,
    /// Combining marks: skipped when looking for neighbors.
    Transparent,
    None,
}

/// The joining type of `c` and its first presentation form (isolated,
/// then final, initial and medial for dual-joining letters).
fn arabic(c: char) -> (Joining, u32) {
    use Joining::{Causing, Dual, None as N, Right, Transparent};
    let c = c as u32;
    match c {
        0x0621 => (N, 0xFE80),
        0x0622 => (Right, 0xFE81),
        0x0623 => (Right, 0xFE83),
        0x0624 => (Right, 0xFE85),
        0x0625 => (Right, 0xFE87),
        0x0626 => (Dual, 0xFE89),
        0x0627 => (Right, 0xFE8D),
        0x0628 => (Dual, 0xFE8F),
        0x0629 => (Right, 0xFE93),
        0x062A => (Dual, 0xFE95),
        0x062B => (Dual, 0xFE99),
        0x062C => (Dual, 0xFE9D),
        0x062D => (Dual, 0xFEA1),
        0x062E => (Dual, 0xFEA5),
        0x062F => (Right, 0xFEA9),
        0x0630 => (Right, 0xFEAB),
        0x0631 => (Right, 0xFEAD),
        0x0632 => (Right, 0xFEAF),
        0x0633 => (Dual, 0xFEB1),
        0x0634 => (Dual, 0xFEB5),
        0x0635 => (Dual, 0xFEB9),
        0x0636 => (Dual, 0xFEBD),
        0x0637 => (Dual, 0xFEC1),
        0x0638 => (Dual, 0xFEC5),
        0x0639 => (Dual, 0xFEC9),
        0x063A => (Dual, 0xFECD),
        0x0640 => (Causing, 0),
        0x0641 => (Dual, 0xFED1),
        0x0642 => (Dual, 0xFED5),
        0x0643 => (Dual, 0xFED9),
        0x0644 => (Dual, 0xFEDD),
        0x0645 => (Dual, 0xFEE1),
        0x0646 => (Dual, 0xFEE5),
        0x0647 => (Dual, 0xFEE9),
        0x0648 => (Right, 0xFEED),
        0x0649 => (Right, 0xFEEF),
        0x064A => (Dual, 0xFEF1),
        0x0671 => (Right, 0xFB50),
        0x067E => (Dual, 0xFB56),
        0x0686 => (Dual, 0xFB7A),
        0x0698 => (Right, 0xFB8A),
        0x06A9 => (Dual, 0xFB8E),
        0x06AF => (Dual, 0xFB92),
        0x06CC => (Dual, 0xFBFC),
        0x064B..=0x065F
        | 0x0670
        | 0x06D6..=0x06DC
        | 0x06DF..=0x06E4
        | 0x06E7
        | 0x06E8
        | 0x06EA..=0x06ED => (Transparent, 0),
        _ => (N, 0),
    }
}

/// The lam-alef ligature (isolated form) of an alef after a lam.
fn lam_alef(alef: char) -> Option<u32> {
    match alef {
        '\u{0622}' => Some(0xFEF5),
        '\u{0623}' => Some(0xFEF7),
        '\u{0625}' => Some(0xFEF9),
        '\u{0627}' => Some(0xFEFB),
        _ => None,
    }
}

/// Whether a letter of joining type `j` connects to the letter after it.
fn joins_next(j: Joining) -> bool {
    matches!(j, Joining::Dual | Joining::Causing)
}

/// Whether a letter of joining type `j` connects to the letter before it.
fn joins_prev(j: Joining) -> bool {
    matches!(j, Joining::Dual | Joining::Right | Joining::Causing)
}

/// The Arabic letters of `line` in their contextual presentation forms
/// (logical order).
pub fn shape(line: &str) -> Cow<'_, str> {
    if !line.chars().any(|c| ('\u{0621}'..='\u{06FF}').contains(&c)) {
        return Cow::Borrowed(line);
    }
    let chars: Vec<char> = line.chars().collect();
    let kinds: Vec<Joining> = chars.iter().map(|&c| arabic(c).0).collect();
    // the neighbors of a letter, skipping the combining marks
    let prev = |i: usize| (0..i).rev().find(|&k| kinds[k] != Joining::Transparent);
    let next = |i: usize| (i + 1..chars.len()).find(|&k| kinds[k] != Joining::Transparent);

    let mut out = String::with_capacity(line.len() * 3 / 2);
    let mut skip = None;
    for (i, &c) in chars.iter().enumerate() {
        if skip == Some(i) {
            continue;
        }
        let (kind, base) = arabic(c);
        if base == 0 {
            out.push(c);
            continue;
        }
        let after_joining = prev(i).is_some_and(|p| joins_next(kinds[p]));
        let linked_prev = after_joining && joins_prev(kind);
        // lam followed by alef: one ligature, isolated or final
        if c == '\u{0644}' {
            if let Some((n, lig)) = next(i).and_then(|n| lam_alef(chars[n]).map(|l| (n, l))) {
                let form = if linked_prev { lig + 1 } else { lig };
                out.push(char::from_u32(form).unwrap_or(c));
                // the marks between them stay after the ligature
                for &m in &chars[i + 1..n] {
                    out.push(m);
                }
                skip = Some(n);
                continue;
            }
        }
        let linked_next = joins_next(kind) && next(i).is_some_and(|n| joins_prev(kinds[n]));
        let offset = match (kind, linked_prev, linked_next) {
            (Joining::Dual, true, true) => 3,
            (Joining::Dual, false, true) => 2,
            (Joining::Dual | Joining::Right, true, _) => 1,
            _ => 0,
        };
        out.push(char::from_u32(base + offset).unwrap_or(c));
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_labels_start_on_the_right_in_rtl() {
        use crate::core::locale::{self, Catalog};
        use crate::core::resources::font::Alignment;
        assert_eq!(Alignment::start(), Alignment::Left);
        let ar: &'static Catalog = Box::leak(Box::new(Catalog::parse("ar", "")));
        locale::set_catalog(Some(ar));
        assert_eq!(Alignment::start(), Alignment::Right);
        let fr: &'static Catalog = Box::leak(Box::new(Catalog::parse("fr", "")));
        locale::set_catalog(Some(fr));
        assert_eq!(Alignment::start(), Alignment::Left);
        locale::set_catalog(None);
    }

    #[test]
    fn left_to_right_text_is_untouched() {
        assert!(matches!(
            visual("SUPER MARIO BROS. (USA)"),
            Cow::Borrowed(_)
        ));
        assert!(matches!(visual(""), Cow::Borrowed(_)));
        assert!(!has_rtl("Pokémon 日本語"));
    }

    #[test]
    fn hebrew_is_reversed_with_mirrored_brackets() {
        // "שלום (עולם)" displayed right to left
        assert_eq!(visual("שלום (עולם)"), "(םלוע) םולש");
        // numbers and Latin words keep their order inside
        assert_eq!(visual("גרסה 1.2"), "1.2 הסרג");
        assert_eq!(visual("MiSTer מצב"), "MiSTer בצמ");
    }

    #[test]
    fn each_line_is_reordered_on_its_own() {
        assert_eq!(visual("אב\nABC\nגד"), "בא\nABC\nדג");
    }

    #[test]
    fn arabic_letters_take_their_contextual_forms() {
        // بيت: beh initial, yeh medial, teh final
        assert_eq!(shape("بيت"), "\u{FE91}\u{FEF4}\u{FE96}");
        // دار: dal and alef do not join forward, so all three are isolated
        assert_eq!(shape("دار"), "\u{FEA9}\u{FE8D}\u{FEAD}");
        // lam-alef ligature, isolated then final after a joining letter
        assert_eq!(shape("لا"), "\u{FEFB}");
        assert_eq!(shape("سلام"), "\u{FEB3}\u{FEFC}\u{FEE1}");
        // marks are transparent
        assert_eq!(shape("بَت"), "\u{FE91}\u{064E}\u{FE96}");
        // a lone letter is isolated
        assert_eq!(shape("ب"), "\u{FE8F}");
    }

    #[test]
    fn arabic_is_shaped_then_reordered() {
        // "العربية": alef isolated, lam-... displayed right to left
        let v = visual("العربية");
        assert!(
            v.chars().all(|c| (0xFE70..=0xFEFF).contains(&(c as u32))),
            "{v:?}"
        );
        // the last logical letter (teh marbuta, final) is displayed first
        assert_eq!(v.chars().next(), Some('\u{FE94}'));
    }
}
