//! `mister::crt`: not an ES file (platform layer). MiSTerStation on an
//! analog CRT through stock Main_MiSTer and the official menu core, phase
//! 1 of `docs/research/mister-scripts-discs-crt.md` (see
//! `docs/porting/mister-crt.md`).
//!
//! With `fb_terminal=2`, no `vga_scaler` and no direct video (Main's
//! `con_crt`, written by SYSTEM SETTINGS > DISPLAY > CRT OUTPUT), Main
//! sizes its console 640x240 (288 with `menu_pal`), or twice the rows with
//! `forced_scandoubler`, and the official menu core's `console_out` shows
//! that framebuffer 1:1 on the analog output at 15 or 31 kHz, while HDMI
//! shows it through the scaler. The screen owner ([`detect`], once per
//! acquisition) then:
//!
//! * does not load MiSTerStation's menu core (whose compositor has no
//!   analog reader yet), and loads the official one when MiSTerStation's
//!   runs;
//! * keeps Main's console size as the framebuffer's;
//! * at 15 kHz, has the themes laid out at 640x480 (twice the rows) and the
//!   framebuffer display ([`line_pairs`]) write each framebuffer row as
//!   the average of two rendered rows; at 31 kHz the frame is copied 1:1.
//!
//! Free when unused: the console size is read anyway at each acquisition;
//! the INI is read only when that size is one of `con_crt`'s, which an
//! HDMI output gives only for a 640x480 or 640x576 mode at `fb_size` 1.

use std::cell::Cell;

use super::framebuffer::MainIni;

/// The analog output's line rate of Main's CRT console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrtConsole {
    /// 640x240 (288): 240p / 288p.
    Khz15,
    /// 640x480 (576): `forced_scandoubler`.
    Khz31,
}

/// The CRT console size `width` x `height` is, if it is one of Main's
/// (`video_fb_config`: `con_width = 640`, `con_height = (menu_pal ? 288 :
/// 240) * (forced_scandoubler ? 2 : 1)`).
#[must_use]
pub fn console_kind(width: u32, height: u32) -> Option<CrtConsole> {
    match (width, height) {
        (640, 240 | 288) => Some(CrtConsole::Khz15),
        (640, 480 | 576) => Some(CrtConsole::Khz31),
        _ => None,
    }
}

/// Main's console is on the analog output: a CRT console size
/// ([`console_kind`]) that Main's INI explains ([`ini_says_crt`]).
#[must_use]
pub fn detect(width: u32, height: u32, ini: &mut MainIni) -> Option<CrtConsole> {
    console_kind(width, height).filter(|_| ini_says_crt(ini))
}

/// Whether the INI Main reads gives the menu core `con_crt` (the
/// acquisition's read of the INI, about 20 KB). Builds without the MiSTer
/// system layer have no INI reader: never.
#[cfg(any(feature = "mister-system", test))]
fn ini_says_crt(ini: &mut MainIni) -> bool {
    use super::system::crt::CrtOutput;
    #[cfg(test)]
    if let Some(fake) = TEST_INI_SAYS_CRT.with(std::cell::Cell::get) {
        return fake;
    }
    ini.config()
        .is_some_and(|c| CrtOutput::of_config(c) != CrtOutput::Off)
}

#[cfg(not(any(feature = "mister-system", test)))]
fn ini_says_crt(_ini: &mut MainIni) -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static TEST_INI_SAYS_CRT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Tests: makes [`detect`]'s INI check answer `fake` on this thread.
#[cfg(test)]
pub(crate) fn set_test_ini_says_crt(fake: Option<bool>) {
    TEST_INI_SAYS_CRT.with(|f| f.set(fake));
}

thread_local! {
    /// The screen owner's last acquisition found a 15 kHz CRT console (the
    /// screen owner and the display both live on the UI thread).
    static LINE_PAIRS: Cell<bool> = const { Cell::new(false) };
}

/// Records what the last acquisition found (`FbOwner::acquire`).
pub fn set_console(console: Option<CrtConsole>) {
    LINE_PAIRS.with(|l| l.set(console == Some(CrtConsole::Khz15)));
}

/// Whether the display lays the screen out with twice the framebuffer's
/// rows, each framebuffer row the average of two (a 15 kHz CRT console).
#[must_use]
pub fn line_pairs() -> bool {
    LINE_PAIRS.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_s_crt_console_sizes() {
        assert_eq!(console_kind(640, 240), Some(CrtConsole::Khz15));
        assert_eq!(console_kind(640, 288), Some(CrtConsole::Khz15));
        assert_eq!(console_kind(640, 480), Some(CrtConsole::Khz31));
        assert_eq!(console_kind(640, 576), Some(CrtConsole::Khz31));
        assert_eq!(console_kind(960, 540), None);
        assert_eq!(console_kind(320, 240), None);
        assert_eq!(console_kind(640, 360), None);
    }

    #[test]
    fn detection_needs_the_ini_too() {
        let ini = &mut MainIni::default();
        set_test_ini_says_crt(Some(false));
        assert_eq!(detect(640, 240, ini), None);
        set_test_ini_says_crt(Some(true));
        assert_eq!(detect(640, 240, ini), Some(CrtConsole::Khz15));
        assert_eq!(detect(640, 480, ini), Some(CrtConsole::Khz31));
        assert_eq!(detect(1920, 1080, ini), None);
        set_test_ini_says_crt(None);
    }

    #[test]
    fn only_a_15_khz_console_pairs_lines() {
        set_console(Some(CrtConsole::Khz15));
        assert!(line_pairs());
        set_console(Some(CrtConsole::Khz31));
        assert!(!line_pairs());
        set_console(Some(CrtConsole::Khz15));
        set_console(None);
        assert!(!line_pairs());
    }
}
