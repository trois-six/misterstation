//! `mister::sinden`: not an ES file (platform layer).
//!
//! What a light gun game launched on a core's Sinden build
//! (`launcher::sinden_reference`) needs on the MiSTer side, so that the
//! user never defines buttons nor changes a core option by hand:
//!
//! * **A settings name of its own**: the MGL says `<setname
//!   same_dir="1"><Core>-Sinden</setname>` ([`prepare_mgl`]). Main uses the
//!   setname as the core's name for its `.CFG` and input maps
//!   (`user_io_name_override`, `user_io_create_config_name`,
//!   `get_map_name`), so nothing below changes the official core's
//!   settings; `same_dir` keeps the core's games folder. Main writes the
//!   setname to `/tmp/CORENAME` too.
//! * **Main's menu map per gun**, `config/inputs/input_<vid>_<pid>_v3.map`:
//!   Main gives a device a player only when a pressed button matches it
//!   (`input.cpp`, `assign_btn` over `mmap[SYS_BTN_RIGHT..START]`), and a
//!   Sinden is not in its controller database.
//! * **The core's button map per gun**,
//!   `config/inputs/<setname>_input_<vid>_<pid>_v3.map`: index `i` is the
//!   core's joystick bit `i` (0-3 the d-pad, then the `J1` names); an
//!   entry's high 16 bits are a second code (Main tests `map[i] & 0xFFFF`
//!   and `map[i] >> 16`).
//! * **The core's options**, `config/<setname>.CFG`: Main's 16-byte
//!   `cur_status`, bit `n` in byte `n / 8`, bit `n % 8`, the options at
//!   their defaults (0) but the gun's. No Sinden core's `CONF_STR` has a
//!   `v,` line, so Main reads `<setname>.CFG` without a version suffix.
//! * **The game's peripheral**, where a core offers several (PSX: `GunCon`
//!   or Justifier, SNES: Super Scope or Justifier, `MegaCD`: Justifier or
//!   Menacer): an MGL `<option>` at each launch, from the game's
//!   `<gun type>` in `gamesdb.xml` ([`mgl_options`]); the `.CFG` is shared
//!   by every game of the core.
//!
//! Each file is written only when missing ([`write_missing`]), atomically,
//! and logged: the user's own mapping or settings are never replaced.
//!
//! The codes are those of a Sinden in joystick mode with Sinden's default
//! `JoystickMode` buttons (`MrLightgun`'s MiSTer guide and the native driver,
//! `core::sinden`, use that mode on a MiSTer): joystick button `N` is
//! evdev code `0x11f + N`.
//!
//! The per-core data ([`CORES`]) comes from each core's `CONF_STR` in the
//! source the Sinden cores database builds it from (the official
//! MiSTer-devel repositories, checked 2026-11-23):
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
//! Cost: nothing unless a light gun game is launched on a Sinden core;
//! then a `stat` per file and, the first time, the writes (128 or 16
//! bytes each).

use std::path::{Path, PathBuf};

use super::mgl::{Mgl, MglOption};

/// A gun's USB vendor and product ids (Main's `<vid>_<pid>` device id).
pub type UsbId = (u16, u16);

/// The suffix of a Sinden build's name (`PSX-Sinden_<date>.rbf`), which
/// is also its settings name (`PSX-Sinden`).
pub const SUFFIX: &str = "-Sinden";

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

use button::{FIRE, FRONT_LEFT, FRONT_RIGHT, REAR_LEFT, REAR_RIGHT};

/// Entries of a Main input map (`NUMBUTTONS`).
const MAP_ENTRIES: usize = 32;
/// Size of Main's `cur_status`, the `.CFG` file.
const STATUS_BYTES: usize = 16;

/// The d-pad, joystick bits 0-3 of every core and `SYS_BTN_RIGHT` to
/// `SYS_BTN_UP` of the menu map.
const DPAD: [(usize, u32); 4] = [
    (0, button::RIGHT),
    (1, button::LEFT),
    (2, button::DOWN),
    (3, button::UP),
];

/// Main's menu map (`SYS_BTN_*`, `input.h`): A the trigger, B rear left,
/// X front left, Select rear right, Start front right (checked on the
/// board, 2026-11-23); Y, L and R unused.
const MENU_BUTTONS: [(usize, u32); 5] = [
    (4, button::TRIGGER), // SYS_BTN_A
    (5, REAR_LEFT),       // SYS_BTN_B
    (6, FRONT_LEFT),      // SYS_BTN_X
    (10, REAR_RIGHT),     // SYS_BTN_SELECT
    (11, FRONT_RIGHT),    // SYS_BTN_START
];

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

/// What a Sinden core needs for a light gun game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SindenCore {
    /// The core's file name without `-Sinden` and date (`PSX`).
    pub core: &'static str,
    /// The `.CFG` options (the others stay at 0, their default).
    pub status: &'static [StatusField],
    /// The core map's buttons beyond the d-pad: (joystick bit, codes).
    pub buttons: &'static [(usize, u32)],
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
// Control Joy1, Gun Fire Joy, its Swap Joysticks values); the buttons put
// the gun's fire on the trigger, Start (or the core's start button) on
// the front right button and the side buttons on the core's gun buttons.

/// NES: the Zapper on joystick 1, fired by the joystick.
const NES: SindenCore = SindenCore {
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
        (4, FRONT_LEFT),
        (5, REAR_LEFT),
        (6, REAR_RIGHT),
        (7, FRONT_RIGHT),
        (10, FIRE),
    ],
    peripheral: &[],
};

/// SNES: the Super Scope (or Justifier) on joystick 1, joystick buttons.
const SNES: SindenCore = SindenCore {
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
        (4, FIRE),
        (5, FRONT_LEFT),
        (6, REAR_LEFT),
        (7, REAR_RIGHT),
        (11, FRONT_RIGHT),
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
const SEGA_16BIT_BUTTONS: &[(usize, u32)] = &[
    (4, FIRE),
    (5, FRONT_LEFT),
    (6, REAR_LEFT),
    (7, FRONT_RIGHT),
    (8, REAR_RIGHT),
];

/// Genesis: Menacer or Justifier, chosen by the core per cartridge.
const GENESIS: SindenCore = SindenCore {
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
const MEGADRIVE: SindenCore = SindenCore {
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
const MEGACD: SindenCore = SindenCore {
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
const SMS: SindenCore = SindenCore {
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
    buttons: &[(4, FIRE), (5, FRONT_LEFT), (6, FRONT_RIGHT)],
    peripheral: &[],
};

/// Atari7800: the light gun on port 1, joystick 1.
const ATARI7800: SindenCore = SindenCore {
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
    buttons: &[(4, FIRE), (6, REAR_LEFT), (7, REAR_RIGHT), (8, FRONT_RIGHT)],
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
const PSX_BUTTONS: &[(usize, u32)] = &[
    (4, FRONT_RIGHT),
    (5, FIRE),
    (6, REAR_LEFT),
    (8, REAR_RIGHT),
    (9, FRONT_LEFT),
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
const SATURN_BUTTONS: &[(usize, u32)] =
    &[(4, FIRE), (5, FRONT_LEFT), (6, REAR_LEFT), (7, FRONT_RIGHT)];

/// Every core of the Sinden cores database with a light gun (`InputTest`
/// has no gun option: it only gets the menu map).
pub const CORES: &[SindenCore] = &[
    ATARI7800,
    GENESIS,
    MEGADRIVE,
    MEGACD,
    SMS,
    NES,
    SNES,
    SindenCore {
        core: "PSX",
        status: PSX_STATUS,
        buttons: PSX_BUTTONS,
        peripheral: PSX_PERIPHERAL,
    },
    SindenCore {
        core: "PSX_DualSDRAM",
        status: PSX_STATUS,
        buttons: PSX_BUTTONS,
        peripheral: PSX_PERIPHERAL,
    },
    SindenCore {
        core: "Saturn",
        status: SATURN_STATUS,
        buttons: SATURN_BUTTONS,
        peripheral: &[],
    },
    SindenCore {
        core: "Saturn_DS",
        status: SATURN_STATUS,
        buttons: SATURN_BUTTONS,
        peripheral: &[],
    },
];

/// The data of the core named `core` (`PSX`), case-insensitively.
#[must_use]
pub fn find(core: &str) -> Option<&'static SindenCore> {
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

/// The core a Sinden settings name stands for (`PSX-Sinden` → `PSX`); any
/// other name as is. Main writes the setname to `/tmp/CORENAME`.
#[must_use]
pub fn core_of(name: &str) -> &str {
    name.strip_suffix(SUFFIX).unwrap_or(name)
}

/// The MGL options choosing the peripheral of a game whose gun
/// `gamesdb.xml` describes as `gun_type` (`justifier`), for `core`.
#[must_use]
pub fn mgl_options(core: &SindenCore, gun_type: Option<&str>) -> Vec<MglOption> {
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

/// Makes `mgl`, whose `<rbf>` is a Sinden build, use the build's own
/// settings name (`same_dir`: the official core's games folder) and the
/// game's peripheral. Returns the setname; `None` (nothing changed) when
/// `<rbf>` is no Sinden build.
pub fn prepare_mgl(mgl: &mut Mgl, gun_type: Option<&str>) -> Option<String> {
    let set = setname(&mgl.rbf)?.to_owned();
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

/// Main's menu map of a Sinden (`input_<vid>_<pid>_v3.map`).
#[must_use]
pub fn menu_map() -> Vec<u8> {
    map_bytes(DPAD.into_iter().chain(MENU_BUTTONS))
}

/// The core map of `core` (`<setname>_input_<vid>_<pid>_v3.map`).
#[must_use]
pub fn core_map(core: &SindenCore) -> Vec<u8> {
    map_bytes(DPAD.into_iter().chain(core.buttons.iter().copied()))
}

/// The `.CFG` of `core`: Main's `cur_status` with the gun's options.
#[must_use]
pub fn status_bytes(core: &SindenCore) -> [u8; STATUS_BYTES] {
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
/// (`input.cpp`, `idstr`).
fn device_id((vendor, product): UsbId) -> String {
    format!("{vendor:04x}_{product:04x}")
}

/// The files a Sinden launch of the setname `set` needs under `fat`
/// (Main's root), for the guns `guns`: `(path, content)`, the menu maps
/// first. Only the menu maps for a core missing from [`CORES`].
#[must_use]
pub fn files(fat: &Path, set: &str, guns: &[UsbId]) -> Vec<(PathBuf, Vec<u8>)> {
    let config = fat.join("config");
    let inputs = config.join("inputs");
    let core = find(core_of(set));
    let mut out = Vec::with_capacity(2 * guns.len() + 1);
    for &gun in guns {
        let id = device_id(gun);
        out.push((inputs.join(format!("input_{id}_v3.map")), menu_map()));
    }
    if let Some(core) = core {
        for &gun in guns {
            let id = device_id(gun);
            out.push((
                inputs.join(format!("{set}_input_{id}_v3.map")),
                core_map(core),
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
pub fn write_missing(fat: &Path, set: &str, guns: &[UsbId]) -> Vec<PathBuf> {
    let mut written = Vec::new();
    for (path, data) in files(fat, set, guns) {
        // a symbolic link or anything else at the path is the user's
        if path.symlink_metadata().is_ok() {
            continue;
        }
        if let Some(dir) = path.parent()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            log::warn!("MiSTer: Sinden: cannot create {}: {e}", dir.display());
            continue;
        }
        match crate::core::utils::file_system_util::write_file_atomic(
            &path.to_string_lossy(),
            &data,
        ) {
            Ok(()) => {
                log::info!("MiSTer: Sinden: wrote {}", path.display());
                written.push(path);
            }
            Err(e) => log::warn!("MiSTer: Sinden: cannot write {}: {e}", path.display()),
        }
    }
    written
}

#[cfg(test)]
mod tests;
