//! `mister::osd`: not an ES file (platform layer). Which button opens
//! Main_MiSTer's OSD in the mapping written for a device: the choice
//! shared by the ES-to-Main conversion
//! (`system::input_map::convert`, only built with the MiSTer system menus)
//! and by a light gun's menu map ([`super::light_gun::fill_osd`], always
//! built). Main's OSD entries are `SYS_BTN_OSD_1` and `SYS_BTN_OSD_2`
//! (indexes 21 and 22 of a map, `input.h`): two different codes make a
//! combo of two buttons pressed together.

/// `BTN_MODE`: the guide button, Main's default OSD button.
pub const BTN_MODE: u16 = 0x13c;

/// Where the OSD button of the written mapping comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsdChoice {
    /// ES's hotkey, on a button no other entry uses.
    Hotkey,
    /// ES's hotkey shares its button (usually with Select): the OSD is the
    /// combo of the hotkey and Start (Select when the hotkey is Start).
    HotkeyCombo,
    /// The existing file's OSD button or combo, kept.
    Kept,
    /// No hotkey: the guide button (`BTN_MODE`), Main's own default.
    Guide,
    /// No hotkey nor guide button: the Select + Start combo.
    SelectStart,
    /// No OSD button (keyboard F12 or the MiSTer's OSD button only).
    None,
}

/// The OSD button of a device that has no ES hotkey and no OSD button to
/// keep: the guide button (`BTN_MODE`) when the device has it and no other
/// entry uses it (`guide`), else the Select + Start combo, else none.
/// Returns Main's two OSD entries and where they come from. The same rule
/// gives a light gun's menu map its OSD combo ([`super::light_gun::fill_osd`]).
#[must_use]
pub fn no_hotkey_osd(select: u32, start: u32, guide: bool) -> (u32, u32, OsdChoice) {
    if guide {
        let g = u32::from(BTN_MODE);
        (g, g, OsdChoice::Guide)
    } else if select != 0 && start != 0 {
        (select, start, OsdChoice::SelectStart)
    } else {
        (0, 0, OsdChoice::None)
    }
}
