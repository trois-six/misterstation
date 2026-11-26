//! `mister::light_gun`: not an ES file (platform layer).
//!
//! What a light gun game launched with a light gun Main_MiSTer knows
//! (`sysfs::main_gun`: a gun Main gives `QUIRK_LIGHTGUN`,
//! `QUIRK_LIGHTGUN_CRT` or `QUIRK_LIGHTGUN_MOUSE`) needs on the MiSTer
//! side, so that the user never defines buttons nor changes a core option
//! by hand:
//!
//! * **Its core**: a Sinden finds the screen by a white border, which
//!   only the core's Sinden build draws (`launcher::sinden_reference`,
//!   `_LightGun/<Core>-Sinden`); every other gun uses the official core.
//!   With a Sinden and another gun, the Sinden build (the official core
//!   plus the border: the other gun works there too).
//! * **A settings name of its own**: the MGL says `<setname
//!   same_dir="1"><Core>-Sinden</setname>` for a Sinden build and
//!   `<Core>-Gun` for the official core of a core of [`CORES`]
//!   ([`prepare_mgl`]). Main uses the setname as the core's name for its
//!   `.CFG` and input maps (`user_io_name_override`,
//!   `user_io_create_config_name`, `get_map_name`), so nothing below
//!   changes the official core's settings; `same_dir` keeps the core's
//!   games folder. Main writes the setname to `/tmp/CORENAME` too. One
//!   name for every gun of a core: the gun options are the same for all
//!   of them (below), and the maps are per gun already (their names carry
//!   the gun's USB ids), so several kinds of guns share one setname.
//! * **Main's menu map per gun**, `config/inputs/input_<vid>_<pid>_v3.map`:
//!   Main gives a device a player only when a pressed button matches it
//!   (`input.cpp`, `assign_btn` over `mmap[SYS_BTN_RIGHT..START]`; a
//!   `QUIRK_LIGHTGUN_MOUSE` gun also by its trigger), and the guns are not
//!   in its controller database.
//! * **The core's button map per gun**,
//!   `config/inputs/<setname>_input_<vid>_<pid>_v3.map`: index `i` is the
//!   core's joystick bit `i` (0-3 the d-pad, then the `J1` names); an
//!   entry's high 16 bits are a second code (Main tests `map[i] & 0xFFFF`
//!   and `map[i] >> 16`).
//! * **The core's options**, `config/<setname>.CFG`: Main's 16-byte
//!   `cur_status`, bit `n` in byte `n / 8`, bit `n % 8`, the options at
//!   their defaults (0) but the gun's. No gun core's `CONF_STR` has a `v,`
//!   line, so Main reads `<setname>.CFG` without a version suffix.
//! * **The game's peripheral**, where a core offers several (PSX: `GunCon`
//!   or Justifier, SNES: Super Scope or Justifier, `MegaCD`: Justifier or
//!   Menacer): an MGL `<option>` at each launch, from the game's
//!   `<gun type>` in `gamesdb.xml` ([`mgl_options`]); the `.CFG` is shared
//!   by every game of the core.
//!
//! Each file is written only when missing ([`write_missing`]), atomically,
//! and logged: the user's own mapping or settings are never replaced. The
//! one change to an existing file is [`fill_osd`]: the OSD combo of a
//! gun's menu map that has none.
//!
//! # How Main delivers a gun, and the core options
//!
//! Main gives every gun it recognises the `lightgun` flag: its `ABS_X` /
//! `ABS_Y` become the player's joystick analog (`input.cpp` @ `ac2e102`,
//! lines 3624-3631), never the mouse. Its buttons go through the joystick
//! map (`QUIRK_LIGHTGUN_MOUSE` guns' mouse buttons included, line 2867).
//! So every gun is selected the same way in each core: "Gun Control"
//! Joy1 and "Gun Fire" Joy (or the core's equivalent), the values of the
//! Sinden table checked on the board, for player 1's gun.
//!
//! # The guns' buttons
//!
//! The maps use each gun's codes as Main receives them on MiSTer Linux
//! ([`gun_layout`], the gun's buttons by role: fire, A, B, Start, Select,
//! the d-pad; a Sinden's from the mode its driver set, `MainGun::
//! sinden_mode`); a gun whose codes depend on a closed firmware's mode
//! gets the core's options but no map (the user defines its buttons once
//! in Main's menu):
//!
//! | Gun | Main quirk (`input.cpp`) | Codes (source) | Maps |
//! |---|---|---|---|
//! | Sinden | `LIGHTGUN` (5389-5403) | joystick mode: button `N` = `0x11f + N` (Sinden's `JoystickMode`, checked on the board 2026-11-23); mouse and keyboard mode: Main gives the gun no player ([`SINDEN_MOUSE_MAPPED`]) | joystick mode only |
//! | `GunCon` 2 | `LIGHTGUN_CRT` (5299-5309) | `hid-guncon2.c`: trigger `BTN_X`, A `BTN_A`, B `BTN_B`, C `BTN_Y`, Start `BTN_START`, Select `BTN_SELECT`, d-pad `ABS_HAT0X/Y` read by Main as `KEY_EMU` keys (6038-6078, `input.h`:120) | yes |
//! | `GunCon` 3 | `LIGHTGUN` (5311-5321) | `hid-guncon3.c`: trigger `BTN_A`, A1 `BTN_B`, B1 `BTN_Y`, C1 (Select) `BTN_SELECT`, C2 (Start) `BTN_THUMBL`, stick B as `BTN_TRIGGER_HAPPY1-4` | yes |
//! | X-Gunner | `LIGHTGUN_MOUSE` (5323-5333) | trigger `BTN_LEFT` (Main's `BTN_MOUSE`, 3066), `BTN_MIDDLE` (Batocera's `xgunner-lightguns-add`); its other buttons are keyboard keys, Main's keyboard | yes |
//! | Retro Shooter | `LIGHTGUN_MOUSE` (5377-5387) | trigger `BTN_LEFT`, reload `BTN_RIGHT`, stick `BTN_MIDDLE` (Batocera's `retroshooter-guns-add`); the others are keyboard keys | yes |
//! | GUN4IR, `OpenFIRE`, Blamcon, `GunCon` adapters | `LIGHTGUN` | the firmware's gamepad mode: not in the sources | no |
//!
//! The kernel drivers are MiSTer-devel/Linux-Kernel_MiSTer
//! `drivers/hid/hid-guncon2.c` and `hid-guncon3.c` @ `2917c67`
//! (`MiSTer-v6.18`).
//!
//! The per-core data ([`CORES`]) comes from each core's `CONF_STR` in the
//! official MiSTer-devel repositories (checked 2026-11-23; the other cores
//! of the light gun systems of `es_systems.cfg`, 3DO, Amstrad, Atari800 /
//! 5200, C64, `ColecoVision`, MSX, X68000, `TurboGrafx16`, have no gun
//! option, checked 2026-11-24):
//!
//! | Core | Source |
//! |---|---|
//! | NES | MiSTer-devel/NES_MiSTer `NES.sv` @ cf7fe6c |
//! | SNES | MiSTer-devel/SNES_MiSTer `SNES.sv` @ 3ac236a |
//! | Genesis | MiSTer-devel/Genesis_MiSTer `Genesis.sv` @ adc0c42 |
//! | `MegaDrive` | MiSTer-devel/MegaDrive_MiSTer `MegaDrive.sv` @ 8f2716f |
//! | `MegaCD` | MiSTer-devel/MegaCD_MiSTer `MegaCD.sv` @ a3a3da8 |
//! | SMS | MiSTer-devel/SMS_MiSTer `SMS.sv` @ bb77fbd |
//! | Atari7800 | MiSTer-devel/Atari7800_MiSTer `Atari7800.sv` @ 0dc8ad2 |
//! | PSX, `PSX_DualSDRAM` | MiSTer-devel/PSX_MiSTer `PSX.sv` @ 4708b47 |
//! | Saturn, `Saturn_DS` | MiSTer-devel/Saturn_MiSTer `Saturn.sv` @ 964714a |
//!
//! Cost: nothing unless a light gun game is launched with such a gun;
//! then a `stat` per file and, the first time, the writes (128 or 16
//! bytes each).

use std::path::{Path, PathBuf};

use super::mgl::{Mgl, MglOption};
use super::osd::{OsdChoice, no_hotkey_osd};
use crate::core::input_manager::light_guns::{GunKind, SindenMode};
use crate::core::input_manager::sysfs::MainGun;

/// A gun's USB vendor and product ids (Main's `<vid>_<pid>` device id).
pub type UsbId = (u16, u16);

/// The suffix of a Sinden build's name (`PSX-Sinden_<date>.rbf`), which
/// is also its settings name (`PSX-Sinden`).
pub const SUFFIX: &str = "-Sinden";

/// The suffix of the settings name of an official core with a light gun
/// (`PSX-Gun`).
pub const GUN_SUFFIX: &str = "-Gun";

/// A gun's button codes as Main receives them, by role (0: none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// The trigger: the menu's A.
    pub trigger: u32,
    /// The cores' fire: the trigger, with a second code when the gun has
    /// one for a shot off screen.
    pub fire: u32,
    /// The gun's first side button (the Sinden's front left).
    pub a: u32,
    /// The second one (the Sinden's rear left).
    pub b: u32,
    /// Start (the Sinden's front right).
    pub start: u32,
    /// Select (the Sinden's rear right).
    pub select: u32,
    /// The d-pad: right, left, down, up.
    pub dpad: [u32; 4],
}

/// The role of a core map's entry (see [`Layout`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Fire,
    A,
    B,
    Start,
    Select,
}

impl Layout {
    /// The code of `role`.
    #[must_use]
    pub fn code(&self, role: Role) -> u32 {
        match role {
            Role::Fire => self.fire,
            Role::A => self.a,
            Role::B => self.b,
            Role::Start => self.start,
            Role::Select => self.select,
        }
    }
}

/// Main's joystick codes of a Sinden in joystick mode, Sinden's default
/// `JoystickMode` buttons (joystick button `N` = evdev `0x11f + N`).
pub mod button {
    /// Button 1: the trigger pulled while aiming at the screen.
    pub const TRIGGER: u32 = 0x120;
    /// Button 2: the trigger pulled off screen (and the pump action).
    pub const TRIGGER_OFFSCREEN: u32 = 0x121;
    /// Button 3.
    pub const FRONT_LEFT: u32 = 0x122;
    /// Button 4.
    pub const FRONT_RIGHT: u32 = 0x123;
    /// Button 5.
    pub const REAR_LEFT: u32 = 0x124;
    /// Button 6.
    pub const REAR_RIGHT: u32 = 0x125;
    /// Button 7.
    pub const UP: u32 = 0x126;
    /// Button 8.
    pub const DOWN: u32 = 0x127;
    /// Button 9.
    pub const LEFT: u32 = 0x128;
    /// Button 10.
    pub const RIGHT: u32 = 0x129;
    /// The trigger anywhere: on screen, or off screen as a second code
    /// (off-screen fire is the reload of the gun games).
    pub const FIRE: u32 = TRIGGER | (TRIGGER_OFFSCREEN << 16);
}

/// Linux input codes (`linux/input-event-codes.h`) and Main's codes for
/// an axis's directions.
mod code {
    pub const KEY_1: u32 = 2;
    pub const KEY_5: u32 = 6;
    pub const KEY_UP: u32 = 103;
    pub const KEY_LEFT: u32 = 105;
    pub const KEY_RIGHT: u32 = 106;
    pub const KEY_DOWN: u32 = 108;
    pub const BTN_LEFT: u32 = 0x110;
    pub const BTN_RIGHT: u32 = 0x111;
    pub const BTN_MIDDLE: u32 = 0x112;
    pub const BTN_A: u32 = 0x130;
    pub const BTN_B: u32 = 0x131;
    pub const BTN_X: u32 = 0x133;
    pub const BTN_Y: u32 = 0x134;
    pub const BTN_SELECT: u32 = 0x13a;
    pub const BTN_START: u32 = 0x13b;
    pub const BTN_THUMBL: u32 = 0x13d;
    pub const BTN_TRIGGER_HAPPY1: u32 = 0x2c0;
    pub const ABS_HAT0X: u32 = 0x10;
    pub const ABS_HAT0Y: u32 = 0x11;
    /// Main's `KEY_EMU` (`input.h`:120, `KEY_MAX + 1`).
    const KEY_EMU: u32 = 0x300;
    /// The key Main makes of an axis at its minimum (`edge` 1) or maximum
    /// (2): `KEY_EMU + (code << 1) - 1 + edge` (`input.cpp`:6068-6076).
    pub const fn axis_key(axis: u32, edge: u32) -> u32 {
        KEY_EMU + (axis << 1) - 1 + edge
    }
}

/// The Sinden in joystick mode (`MrLightgun`'s MiSTer guide and the native
/// driver, `core::sinden`, use that mode on a MiSTer).
pub const SINDEN: Layout = Layout {
    trigger: button::TRIGGER,
    fire: button::FIRE,
    a: button::FRONT_LEFT,
    b: button::REAR_LEFT,
    start: button::FRONT_RIGHT,
    select: button::REAR_RIGHT,
    dpad: [button::RIGHT, button::LEFT, button::DOWN, button::UP],
};

/// The Sinden in mouse and keyboard mode (Sinden's default, `Joystick` 0)
/// with Sinden's default `Button*` keys (sinden-driver's
/// `docs/configuration.md` § 2.7): the trigger the left click (off screen
/// the right click), front left the right click, front right the middle
/// click, rear left the key `1`, rear right the key `5`, the d-pad the
/// arrows. Not written ([`SINDEN_MOUSE_MAPPED`]): kept for the maps if the
/// board shows Main_MiSTer can use them.
pub const SINDEN_MOUSE: Layout = Layout {
    trigger: code::BTN_LEFT,
    fire: code::BTN_LEFT | (code::BTN_RIGHT << 16),
    a: code::BTN_RIGHT,
    b: code::KEY_1,
    start: code::BTN_MIDDLE,
    select: code::KEY_5,
    dpad: [
        code::KEY_RIGHT,
        code::KEY_LEFT,
        code::KEY_DOWN,
        code::KEY_UP,
    ],
};

/// The maps of a Sinden in mouse and keyboard mode: none. Main_MiSTer
/// (`input.cpp` @ `ac2e102`) sends a `QUIRK_LIGHTGUN` device's mouse
/// buttons to the PS/2 mouse before any map (line 2867), its keyboard keys
/// (codes under 256) to the keyboard (lines 2880, 3224), and gives a device
/// a player only for a button of 256 or more matching its menu map
/// (3066-3086); its aim reaches a core only as the analog of a device with
/// a player (`joy_analog`, 2259-2264; 3624-3631). So no map makes a Sinden
/// in mouse mode a light gun of the cores, and a map written for that mode
/// would stay at the path the joystick mode's map needs (the maps are
/// named after the USB ids only, and never replaced). To check on the
/// board (see the porting notes); `Some(&SINDEN_MOUSE)` writes them.
pub const SINDEN_MOUSE_MAPPED: Option<&Layout> = None;

/// The `GunCon` 2 with MiSTer Linux's `hid-guncon2` (lines 116-121; the
/// d-pad is `ABS_HAT0X` / `ABS_HAT0Y`, -1 to 1, lines 98-113).
pub const GUNCON2: Layout = Layout {
    trigger: code::BTN_X,
    fire: code::BTN_X,
    a: code::BTN_A,
    b: code::BTN_B,
    start: code::BTN_START,
    select: code::BTN_SELECT,
    dpad: [
        code::axis_key(code::ABS_HAT0X, 2),
        code::axis_key(code::ABS_HAT0X, 1),
        code::axis_key(code::ABS_HAT0Y, 2),
        code::axis_key(code::ABS_HAT0Y, 1),
    ],
};

/// The `GunCon` 3 with MiSTer Linux's `hid-guncon3` (`guncon3_buttons`,
/// lines 85-91: the trigger, A1/A2, B1/B2, C1/C2, the sticks' buttons;
/// C1 is Select and C2 Start, as Batocera's `guncon3-add` names them).
/// Its stick B is four buttons (`hat_to_buttons`, lines 214-219: right,
/// left, then the high and low Y; low Y is up, as Batocera's
/// `guncon3-add` maps it).
pub const GUNCON3: Layout = Layout {
    trigger: code::BTN_A,
    fire: code::BTN_A,
    a: code::BTN_B,
    b: code::BTN_Y,
    start: code::BTN_THUMBL,
    select: code::BTN_SELECT,
    dpad: [
        code::BTN_TRIGGER_HAPPY1,
        code::BTN_TRIGGER_HAPPY1 + 1,
        code::BTN_TRIGGER_HAPPY1 + 2,
        code::BTN_TRIGGER_HAPPY1 + 3,
    ],
};

/// The X-Gunner (`QUIRK_LIGHTGUN_MOUSE`: its mouse buttons are joystick
/// buttons for Main): the trigger and its middle button (Batocera's
/// `xgunner-lightguns-add` merges `BTN_MIDDLE`); Start, Select and the
/// d-pad are keyboard keys, Main's keyboard.
pub const XGUNNER: Layout = Layout {
    trigger: code::BTN_LEFT,
    fire: code::BTN_LEFT,
    a: code::BTN_MIDDLE,
    b: 0,
    start: 0,
    select: 0,
    dpad: [0; 4],
};

/// The Retro Shooter (`QUIRK_LIGHTGUN_MOUSE`): the trigger, the reload
/// on the right side and the stick's button (Batocera's
/// `retroshooter-guns-add`, lines 46-51); the others are keyboard keys.
pub const RETRO_SHOOTER: Layout = Layout {
    trigger: code::BTN_LEFT,
    fire: code::BTN_LEFT,
    a: code::BTN_RIGHT,
    b: code::BTN_MIDDLE,
    start: 0,
    select: 0,
    dpad: [0; 4],
};

/// The buttons of `gun` as Main receives them, when they are known and
/// mapped: [`layout`] of its kind, a Sinden's from its mode (joystick
/// mode when not known: what `MrLightgun`'s MiSTer guide sets).
#[must_use]
pub fn gun_layout(gun: &MainGun) -> Option<&'static Layout> {
    match (gun.kind, gun.sinden_mode) {
        (GunKind::Sinden, Some(SindenMode::MouseKeyboard)) => SINDEN_MOUSE_MAPPED,
        (kind, _) => layout(kind),
    }
}

/// The buttons of a gun Main sets up, when its codes are known (a Sinden
/// in joystick mode).
#[must_use]
pub fn layout(kind: GunKind) -> Option<&'static Layout> {
    match kind {
        GunKind::Sinden => Some(&SINDEN),
        GunKind::GunCon2 => Some(&GUNCON2),
        GunKind::GunCon3 => Some(&GUNCON3),
        GunKind::XGunner => Some(&XGUNNER),
        GunKind::RetroShooter => Some(&RETRO_SHOOTER),
        _ => None,
    }
}

/// Entries of a Main input map (`NUMBUTTONS`).
const MAP_ENTRIES: usize = 32;
/// Size of Main's `cur_status`, the `.CFG` file.
const STATUS_BYTES: usize = 16;

/// Main's menu map (`SYS_BTN_*`, `input.h`): A the trigger, B the gun's
/// B, X its A, Select, Start (the Sinden's checked on the board,
/// 2026-11-23: B rear left, X front left, Select rear right, Start front
/// right); Y, L and R unused.
fn menu_buttons(layout: &Layout) -> [(usize, u32); 5] {
    [
        (4, layout.trigger), // SYS_BTN_A
        (5, layout.b),       // SYS_BTN_B
        (6, layout.a),       // SYS_BTN_X
        (10, layout.select), // SYS_BTN_SELECT
        (11, layout.start),  // SYS_BTN_START
    ]
}

/// The d-pad, joystick bits 0-3 of every core and `SYS_BTN_RIGHT` to
/// `SYS_BTN_UP` of the menu map.
fn dpad(layout: &Layout) -> [(usize, u32); 4] {
    [
        (0, layout.dpad[0]),
        (1, layout.dpad[1]),
        (2, layout.dpad[2]),
        (3, layout.dpad[3]),
    ]
}

/// One option of a core's `.CFG`: bits `start..=end` of `cur_status`
/// (`o` options already have their 32 added) set to `value`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusField {
    /// The option's label in `CONF_STR`.
    pub label: &'static str,
    pub start: u8,
    pub end: u8,
    pub value: u8,
}

/// A core option choosing the gun's peripheral per game, set by the MGL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peripheral {
    /// The option's label in `CONF_STR`.
    pub option: &'static str,
    /// The choice for a game `gamesdb.xml` does not name a peripheral of
    /// (the system's most common gun).
    pub default: &'static str,
    /// The choice for a `<gun type="justifier"/>` game.
    pub justifier: &'static str,
}

/// What a core needs for a light gun game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GunCore {
    /// The core's file name without suffix and date (`PSX`).
    pub core: &'static str,
    /// The `.CFG` options (the others stay at 0, their default).
    pub status: &'static [StatusField],
    /// The core map's buttons beyond the d-pad: (joystick bit, role).
    pub buttons: &'static [(usize, Role)],
    /// The options choosing the peripheral per game.
    pub peripheral: &'static [Peripheral],
}

const fn field(label: &'static str, start: u8, end: u8, value: u8) -> StatusField {
    StatusField {
        label,
        start,
        end,
        value,
    }
}

// The per-core data. Each value cites its CONF_STR line (file:line at the
// commits listed in the module documentation). `O` letters are bits
// 0-9 then A-V (10-31), `o` the same plus 32, `O[n:m]` explicit bits; a
// choice's value is its position in the list (the first is 0). The gun
// settings follow MrLightgun's MiSTerSindenDriver README per core (Gun
// Control Joy1, Gun Fire Joy, its Swap Joysticks values), which is how
// Main delivers every gun (see the module documentation); the buttons
// put the gun's fire on the trigger, Start (or the core's start button)
// on the gun's Start and its side buttons on the core's gun buttons.

/// NES: the Zapper on joystick 1, fired by the joystick.
const NES: GunCore = GunCore {
    core: "NES",
    status: &[
        // NES.sv:114 "P2o02,Peripheral,None,Zapper(Mouse),Zapper(Joy1),..."
        field("Peripheral", 32, 34, 2),
        // NES.sv:117 "P2OL,Zapper Trigger,Mouse,Joystick;"
        field("Zapper Trigger", 21, 21, 1),
    ],
    // NES.sv:143 "J1,A,B,Select,Start,FDS,Mic,Zapper/Vaus Btn,...": the
    // Zapper's trigger is joystick bit 10 (NES.sv:598 `joyA[10]`)
    buttons: &[
        (4, Role::A),
        (5, Role::B),
        (6, Role::Select),
        (7, Role::Start),
        (10, Role::Fire),
    ],
    peripheral: &[],
};

/// SNES: the Super Scope (or Justifier) on joystick 1, joystick buttons.
const SNES: GunCore = GunCore {
    core: "SNES",
    status: &[
        // SNES.sv:192 "P2OPQ,Super Scope,Disabled,Joy1,Joy2,Mouse;"
        field("Super Scope", 25, 26, 1),
        // SNES.sv:193 "D4P2OR,Super Scope Btn,Joy,Mouse;"
        field("Super Scope Btn", 27, 27, 0),
        // SNES.sv:195 "D4P2o2,Gun Type,Super Scope,Justifier;"
        field("Gun Type", 34, 34, 0),
    ],
    // SNES.sv:211 "J1,A(SS Fire),B(SS Cursor),X(SS TurboSw),Y(SS Pause),
    // LT(SS Cursor),RT(SS Fire),Select,Start,SaveState;"
    buttons: &[
        (4, Role::Fire),
        (5, Role::A),
        (6, Role::B),
        (7, Role::Select),
        (11, Role::Start),
    ],
    // SNES.sv:195 "Gun Type,Super Scope,Justifier"
    peripheral: &[Peripheral {
        option: "Gun Type",
        default: "Super Scope",
        justifier: "Justifier",
    }],
};

/// Genesis, `MegaDrive`, `MegaCD`: `"J1,A,B,C,Start,Mode,X,Y,Z;"`
/// (Genesis.sv:313, MegaDrive.sv:133, MegaCD.sv:238); the gun fires with
/// A, B is the Justifier's reload, Start its start (`lightgun.sv`:
/// `JOY[4]`, `JOY[5]`, `JOY[6]`, `JOY[7]`).
const SEGA_16BIT_BUTTONS: &[(usize, Role)] = &[
    (4, Role::Fire),
    (5, Role::A),
    (6, Role::B),
    (7, Role::Start),
    (8, Role::Select),
];

/// Genesis: Menacer or Justifier, chosen by the core per cartridge.
const GENESIS: GunCore = GunCore {
    core: "Genesis",
    status: &[
        // Genesis.sv:287 "P2O4,Swap Joysticks,No,Yes;"
        field("Swap Joysticks", 4, 4, 1),
        // Genesis.sv:295 "P2o89,Gun Control,Disabled,Joy1,Joy2,Mouse;"
        field("Gun Control", 40, 41, 1),
        // Genesis.sv:296 "D4P2oA,Gun Fire,Joy,Mouse;"
        field("Gun Fire", 42, 42, 0),
    ],
    buttons: SEGA_16BIT_BUTTONS,
    peripheral: &[],
};

/// `MegaDrive`: Menacer or Justifier, chosen by the core per cartridge.
const MEGADRIVE: GunCore = GunCore {
    core: "MegaDrive",
    status: &[
        // MegaDrive.sv:115 "P2O[4],Swap Joysticks,No,Yes;"
        field("Swap Joysticks", 4, 4, 1),
        // MegaDrive.sv:124 "P2O[41:40],Gun Control,Disabled,Joy1,Joy2,Mouse;"
        field("Gun Control", 40, 41, 1),
        // MegaDrive.sv:125 "D4P2O[42],Gun Fire,Joy,Mouse;"
        field("Gun Fire", 42, 42, 0),
    ],
    buttons: SEGA_16BIT_BUTTONS,
    peripheral: &[],
};

/// `MegaCD`: the Justifier (the Sega CD gun games' and `MrLightgun`'s
/// choice), the Menacer an option.
const MEGACD: GunCore = GunCore {
    core: "MegaCD",
    status: &[
        // MegaCD.sv:212 "P2O4,Swap Joysticks,No,Yes;"
        field("Swap Joysticks", 4, 4, 1),
        // MegaCD.sv:219 "P2o89,Gun Control,Disabled,Joy1,Joy2,Mouse;"
        field("Gun Control", 40, 41, 1),
        // MegaCD.sv:220 "D4P2oA,Gun Fire,Joy,Mouse;"
        field("Gun Fire", 42, 42, 0),
        // MegaCD.sv:222 "D4P2oD,Gun Type,Justifier,Menacer;"
        field("Gun Type", 45, 45, 0),
    ],
    buttons: SEGA_16BIT_BUTTONS,
    // MegaCD.sv:222 "Gun Type,Justifier,Menacer"
    peripheral: &[Peripheral {
        option: "Gun Type",
        default: "Justifier",
        justifier: "Justifier",
    }],
};

/// SMS: the Light Phaser on port 1, joystick 1.
const SMS: GunCore = GunCore {
    core: "SMS",
    status: &[
        // SMS.sv:247 "P2O1,Swap Joysticks,No,Yes;"
        field("Swap Joysticks", 1, 1, 0),
        // SMS.sv:254 "D2P2OIJ,Gun Control,Disabled,Joy1,Joy2,Mouse;"
        field("Gun Control", 18, 19, 1),
        // SMS.sv:255 "D4P2OK,Gun Fire,Joy,Mouse;"
        field("Gun Fire", 20, 20, 0),
        // SMS.sv:256 "D4P2OL,Gun Port,Port1,Port2;"
        field("Gun Port", 21, 21, 0),
    ],
    // SMS.sv:270 "J1,Fire 1,Fire 2,Pause,..."; the trigger is Fire 1
    // (`lightgun.sv`: `JOY[4]|JOY[9]`)
    buttons: &[(4, Role::Fire), (5, Role::A), (6, Role::Start)],
    peripheral: &[],
};

/// Atari7800: the light gun on port 1, joystick 1.
const ATARI7800: GunCore = GunCore {
    core: "Atari7800",
    status: &[
        // Atari7800.sv:125 "P2O7,Swap Joysticks,No,Yes;"
        field("Swap Joysticks", 7, 7, 0),
        // Atari7800.sv:127 "P2o69,Port1 Input,Auto,None,Joystick,Lightgun,..."
        field("Port1 Input", 38, 41, 3),
        // Atari7800.sv:136 "P2o01,Gun Control,Joy1,Joy2,Mouse;"
        field("Gun Control", 32, 33, 0),
        // Atari7800.sv:137 "P2o2,Gun Fire,Joy,Mouse;"
        field("Gun Fire", 34, 34, 0),
    ],
    // Atari7800.sv:160 "J,Fire1,Fire2,Pause/B&W,Select,Reset(Start),...";
    // Fire2 also fires the gun (Atari7800.sv:866), so it stays unmapped
    buttons: &[
        (4, Role::Fire),
        (6, Role::B),
        (7, Role::Select),
        (8, Role::Start),
    ],
    peripheral: &[],
};

/// PSX's options and buttons (PSX and `PSX_DualSDRAM`, one `PSX.sv`):
/// checked with Time Crisis on the board, 2026-11-23.
const PSX_STATUS: &[StatusField] = &[
    // PSX.sv:225 "D8O[48:45],Pad1,Dualshock,Off,Digital,Analog,GunCon,..."
    field("Pad1", 45, 48, 4),
    // PSX.sv:226 "D8O[52:49],Pad2,Dualshock,Off,Digital,Analog,GunCon,..."
    field("Pad2", 49, 52, 4),
];
/// PSX.sv:299 `"J1,Triangle(NeGcon B),O(Gun Fire|NeGcon A),X(Gun B|NeGcon
/// I),[](NeGcon II),Select,Start(Gun A),..."`.
const PSX_BUTTONS: &[(usize, Role)] = &[
    (4, Role::Start),
    (5, Role::Fire),
    (6, Role::B),
    (8, Role::Select),
    (9, Role::A),
];
/// PSX.sv:225-226 "Pad1/Pad2,...,GunCon,...,Justifier,...".
const PSX_PERIPHERAL: &[Peripheral] = &[
    Peripheral {
        option: "Pad1",
        default: "GunCon",
        justifier: "Justifier",
    },
    Peripheral {
        option: "Pad2",
        default: "GunCon",
        justifier: "Justifier",
    },
];

/// Saturn's options and buttons (Saturn and `Saturn_DS`, one `Saturn.sv`):
/// the Virtua Gun on both pads, each driven by its joystick.
const SATURN_STATUS: &[StatusField] = &[
    // Saturn.sv:187 "D5P2O[18:15],Pad 1,Digital,Virt LGun,Wheel,..."
    field("Pad 1", 15, 18, 1),
    // Saturn.sv:189 "D6P2O[46],LGun P1 XY Ctrl,Joy 1,Mouse;"
    field("LGun P1 XY Ctrl", 46, 46, 0),
    // Saturn.sv:190 "D6P2O[47],LGun P1 Buttons,Joy 1,Mouse;"
    field("LGun P1 Buttons", 47, 47, 0),
    // Saturn.sv:194 "D5P2O[45:42],Pad 2,Digital,Virt LGun,Wheel,..."
    field("Pad 2", 42, 45, 1),
    // Saturn.sv:196 "D7P2O[57],LGun P2 XY Ctrl,Joy 2,Mouse;"
    field("LGun P2 XY Ctrl", 57, 57, 0),
    // Saturn.sv:197 "D7P2O[58],LGun P2 Buttons,Joy 2,Mouse;"
    field("LGun P2 Buttons", 58, 58, 0),
];
/// Saturn.sv:213 "J1,A,B,C,Start,R,X,Y,Z,L,Coin;": the gun fires with A,
/// B is its reload, Start its start (`lightgun.sv`).
const SATURN_BUTTONS: &[(usize, Role)] = &[
    (4, Role::Fire),
    (5, Role::A),
    (6, Role::B),
    (7, Role::Start),
];

/// Every core with a light gun option (of the Sinden cores database, and
/// of the light gun systems of `es_systems.cfg`; `InputTest`, a Sinden
/// build without a gun option, only gets the menu map).
pub const CORES: &[GunCore] = &[
    ATARI7800,
    GENESIS,
    MEGADRIVE,
    MEGACD,
    SMS,
    NES,
    SNES,
    GunCore {
        core: "PSX",
        status: PSX_STATUS,
        buttons: PSX_BUTTONS,
        peripheral: PSX_PERIPHERAL,
    },
    GunCore {
        core: "PSX_DualSDRAM",
        status: PSX_STATUS,
        buttons: PSX_BUTTONS,
        peripheral: PSX_PERIPHERAL,
    },
    GunCore {
        core: "Saturn",
        status: SATURN_STATUS,
        buttons: SATURN_BUTTONS,
        peripheral: &[],
    },
    GunCore {
        core: "Saturn_DS",
        status: SATURN_STATUS,
        buttons: SATURN_BUTTONS,
        peripheral: &[],
    },
];

/// The data of the core named `core` (`PSX`), case-insensitively.
#[must_use]
pub fn find(core: &str) -> Option<&'static GunCore> {
    CORES.iter().find(|c| c.core.eq_ignore_ascii_case(core))
}

/// The settings name of a Sinden build's `<rbf>` reference
/// (`_LightGun/PSX-Sinden` → `PSX-Sinden`), `None` for another core.
#[must_use]
pub fn setname(rbf: &str) -> Option<&str> {
    let (dir, name) = rbf.rsplit_once('/')?;
    (dir == super::launcher::SINDEN_CORES_DIR
        && name.len() > SUFFIX.len()
        && name.ends_with(SUFFIX))
    .then_some(name)
}

/// The settings name a light gun launch of `<rbf>` uses: a Sinden
/// build's ([`setname`]), else `<Core>-Gun` for an official core of
/// [`CORES`] (`_Console/PSX`, `_Console/PSX_20240101` → `PSX-Gun`, the
/// core's name as [`find`] knows it); `None` for any other core.
#[must_use]
pub fn gun_setname(rbf: &str) -> Option<String> {
    if let Some(set) = setname(rbf) {
        return Some(set.to_owned());
    }
    let file = rbf.rsplit('/').next().unwrap_or(rbf);
    let name = format!("{file}.rbf");
    let core = find(super::cores::rbf_base_name(&name))?;
    Some(format!("{}{GUN_SUFFIX}", core.core))
}

/// The core a gun settings name stands for (`PSX-Sinden`, `PSX-Gun` →
/// `PSX`); any other name as is. Main writes the setname to
/// `/tmp/CORENAME`.
#[must_use]
pub fn core_of(name: &str) -> &str {
    name.strip_suffix(SUFFIX)
        .or_else(|| name.strip_suffix(GUN_SUFFIX))
        .unwrap_or(name)
}

/// The MGL options choosing the peripheral of a game whose gun
/// `gamesdb.xml` describes as `gun_type` (`justifier`), for `core`.
#[must_use]
pub fn mgl_options(core: &GunCore, gun_type: Option<&str>) -> Vec<MglOption> {
    let justifier = gun_type.is_some_and(|t| t.eq_ignore_ascii_case("justifier"));
    core.peripheral
        .iter()
        .map(|p| MglOption {
            name: p.option.to_owned(),
            value: if justifier { p.justifier } else { p.default }.to_owned(),
            page: None,
            default: false,
        })
        .collect()
}

/// Makes `mgl` use its core's light gun settings name ([`gun_setname`]:
/// a Sinden build's, or `<Core>-Gun` for an official core with a gun
/// option; `same_dir`: the official core's games folder) and the game's
/// peripheral. Returns the setname; `None` (nothing changed) for a core
/// without one.
pub fn prepare_mgl(mgl: &mut Mgl, gun_type: Option<&str>) -> Option<String> {
    let set = gun_setname(&mgl.rbf)?;
    if let Some(core) = find(core_of(&set)) {
        for option in mgl_options(core, gun_type) {
            mgl.set_option(option);
        }
    }
    mgl.setname = Some(set.clone());
    mgl.setname_same_dir = true;
    Some(set)
}

/// A Main input map: the entries as 32 little-endian `u32`.
fn map_bytes(entries: impl IntoIterator<Item = (usize, u32)>) -> Vec<u8> {
    let mut map = [0u32; MAP_ENTRIES];
    for (i, code) in entries {
        map[i] = code;
    }
    map.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Main's menu map of a gun (`input_<vid>_<pid>_v3.map`).
#[must_use]
pub fn menu_map(layout: &Layout) -> Vec<u8> {
    map_bytes(dpad(layout).into_iter().chain(menu_buttons(layout)))
}

/// The core map of `core` for a gun (`<setname>_input_<vid>_<pid>_v3.map`).
#[must_use]
pub fn core_map(core: &GunCore, layout: &Layout) -> Vec<u8> {
    map_bytes(
        dpad(layout)
            .into_iter()
            .chain(core.buttons.iter().map(|&(i, role)| (i, layout.code(role)))),
    )
}

/// The `.CFG` of `core`: Main's `cur_status` with the gun's options.
#[must_use]
pub fn status_bytes(core: &GunCore) -> [u8; STATUS_BYTES] {
    let mut status = [0u8; STATUS_BYTES];
    for f in core.status {
        for bit in f.start..=f.end {
            if f.value >> (bit - f.start) & 1 == 1 {
                status[usize::from(bit / 8)] |= 1 << (bit % 8);
            }
        }
    }
    status
}

/// Main's id of a device: `<vid>_<pid>`, lowercase hexadecimal
/// (`input.cpp`, `idstr`, line 5468). Main adds the device's `UNIQ` for
/// some vendors (lines 5446-5465: Arduino `2341`, some Teensy and Reflex
/// Adapt, `RetroZord` and `ControllaBLE` ids): none of them is a gun of
/// [`layout`], the only ones with maps.
fn device_id((vendor, product): UsbId) -> String {
    format!("{vendor:04x}_{product:04x}")
}

/// The files a light gun launch of the setname `set` needs under `fat`
/// (Main's root), for the guns `guns`: `(path, content)`, the menu maps
/// first. The maps only for the guns whose codes are known ([`layout`]),
/// the core's map and `.CFG` only for a core of [`CORES`].
#[must_use]
pub fn files(fat: &Path, set: &str, guns: &[MainGun]) -> Vec<(PathBuf, Vec<u8>)> {
    let config = fat.join("config");
    let inputs = config.join("inputs");
    let core = find(core_of(set));
    let mut mapped: Vec<(UsbId, &Layout)> = Vec::with_capacity(guns.len());
    for gun in guns {
        // one map per USB id (Main's file name): the first mapped gun's
        if let Some(layout) = gun_layout(gun)
            && !mapped.iter().any(|(ids, _)| *ids == gun.ids)
        {
            mapped.push((gun.ids, layout));
        }
    }
    let mut out = Vec::with_capacity(2 * mapped.len() + 1);
    for &(ids, layout) in &mapped {
        let id = device_id(ids);
        out.push((inputs.join(format!("input_{id}_v3.map")), menu_map(layout)));
    }
    if let Some(core) = core {
        for &(ids, layout) in &mapped {
            let id = device_id(ids);
            out.push((
                inputs.join(format!("{set}_input_{id}_v3.map")),
                core_map(core, layout),
            ));
        }
        out.push((
            config.join(format!("{set}.CFG")),
            status_bytes(core).to_vec(),
        ));
    }
    out
}

/// Writes the [`files`] that do not exist yet (atomically: a temporary
/// file renamed), never replacing the user's own; logs each one written
/// and each failure (the launch goes on). Returns the paths written.
#[must_use = "the paths written, for the tests and the log"]
pub fn write_missing(fat: &Path, set: &str, guns: &[MainGun]) -> Vec<PathBuf> {
    for gun in guns.iter().filter(|g| gun_layout(g).is_none()) {
        if gun.sinden_mode == Some(SindenMode::MouseKeyboard) {
            log::warn!(
                "MiSTer: light gun: the Sinden {} is in mouse and keyboard mode: \
                 Main_MiSTer gives it no player, its maps are not written \
                 (set Joystick to 1 in the Sinden configuration)",
                device_id(gun.ids)
            );
        }
    }
    let mut written = Vec::new();
    for (path, data) in files(fat, set, guns) {
        // a symbolic link or anything else at the path is the user's
        if path.symlink_metadata().is_ok() {
            continue;
        }
        if let Some(dir) = path.parent()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            log::warn!("MiSTer: light gun: cannot create {}: {e}", dir.display());
            continue;
        }
        match crate::core::utils::file_system_util::write_file_atomic(
            &path.to_string_lossy(),
            &data,
        ) {
            Ok(()) => {
                log::info!("MiSTer: light gun: wrote {}", path.display());
                written.push(path);
            }
            Err(e) => log::warn!("MiSTer: light gun: cannot write {}: {e}", path.display()),
        }
    }
    written
}

/// The entries of a menu map the OSD combo is made of (`SYS_BTN_SELECT`,
/// `SYS_BTN_START`, `SYS_BTN_OSD_1`, `SYS_BTN_OSD_2`, `input.h`).
const SELECT: usize = 10;
const START: usize = 11;
const OSD: usize = 21;
const OSD_COMBO: usize = 22;

/// Entry `i` of the map `bytes` (at least `MAP_ENTRIES * 4` of them).
fn entry_of(bytes: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([
        bytes[i * 4],
        bytes[i * 4 + 1],
        bytes[i * 4 + 2],
        bytes[i * 4 + 3],
    ])
}

/// What [`osd_fill`] decides for a menu map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsdFill {
    /// Main's two OSD entries (`SYS_BTN_OSD_1`, `SYS_BTN_OSD_2`).
    pub osd: (u32, u32),
    /// Where the combo comes from.
    pub choice: OsdChoice,
}

/// Main's OSD combo for the menu map `bytes` of a gun, when it has none:
/// both OSD entries (21 and 22) are 0 and the map has a Select and a Start
/// (the conversion's rule for a device with no ES hotkey and no guide
/// button, [`no_hotkey_osd`]: the Select + Start combo). `None` when the
/// file is not a whole map, when either entry is set (the user's own
/// choice, or a hold OSD), or when no combo can be made (no Select or no
/// Start, an entry with a second code, both on one button).
#[must_use]
pub fn osd_fill(bytes: &[u8]) -> Option<OsdFill> {
    if bytes.len() != MAP_ENTRIES * 4 {
        return None;
    }
    let entry = |i: usize| entry_of(bytes, i);
    if entry(OSD) != 0 || entry(OSD_COMBO) != 0 {
        return None;
    }
    let (select, start) = (entry(SELECT), entry(START));
    // Main compares a whole entry with the code of an event
    if select > 0xFFFF || start > 0xFFFF || select == start {
        return None;
    }
    let (first, second, choice) = no_hotkey_osd(select, start, false);
    (choice == OsdChoice::SelectStart).then_some(OsdFill {
        osd: (first, second),
        choice,
    })
}

/// Gives the guns' existing menu maps an OSD combo when they have none.
///
/// A gun's menu map (`input_<vid>_<pid>_v3.map`) the user defined in
/// Main's menu, or one written before MiSTerStation filled the OSD
/// entries, has entries 21 and 22 at 0: no button opens Main's OSD, and
/// with only a gun plugged the user cannot leave the core. For each gun
/// of [`layout`] whose map [`osd_fill`] gives a combo, only those two
/// entries are written (the file is otherwise the same bytes),
/// atomically, and logged. A map with either entry set, a symbolic link
/// or anything but a regular file is the user's and is never touched.
/// Returns the paths written.
///
/// Called before `load_core`: Main's new process reopens every device and
/// reads each system map at the device's first event (`input_cb`,
/// `has_mmap`), so the combo works from that launch on.
#[must_use = "the paths written, for the tests and the log"]
pub fn fill_osd(fat: &Path, guns: &[MainGun]) -> Vec<PathBuf> {
    let inputs = fat.join("config/inputs");
    let mut done: Vec<PathBuf> = Vec::new();
    for gun in guns.iter().filter(|g| gun_layout(g).is_some()) {
        let path = inputs.join(format!("input_{}_v3.map", device_id(gun.ids)));
        if done.contains(&path) || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(mut bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(fill) = osd_fill(&bytes) else {
            continue;
        };
        for (entry, code) in [(OSD, fill.osd.0), (OSD_COMBO, fill.osd.1)] {
            bytes[entry * 4..entry * 4 + 4].copy_from_slice(&code.to_le_bytes());
        }
        match crate::core::utils::file_system_util::write_file_atomic(
            &path.to_string_lossy(),
            &bytes,
        ) {
            Ok(()) => {
                log::info!(
                    "MiSTer: light gun: wrote the OSD combo of {}: SELECT + START (0x{:x} + 0x{:x})",
                    path.display(),
                    fill.osd.0,
                    fill.osd.1
                );
                done.push(path);
            }
            Err(e) => log::warn!("MiSTer: light gun: cannot write {}: {e}", path.display()),
        }
    }
    done
}

#[cfg(test)]
mod tests;
