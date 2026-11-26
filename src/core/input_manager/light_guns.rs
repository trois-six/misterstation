//! The light guns known by their USB ids or input device names: not an
//! ES file (Batocera's udev rules for guns and Main_MiSTer's light gun
//! quirks, re-implemented as one table).
//!
//! Batocera marks a gun with udev (`ID_INPUT_GUN`, read by
//! [`super::sysfs::gun_node`] first). Without its rules (MiSTer Linux, a
//! PC; never on a Batocera installation) a gun is recognised here from
//! its input device's `uevent` (USB ids, name, `UNIQ`), read once per
//! event node udev does not mark:
//!
//! * by **Batocera 43.1's rules** (`package/batocera/controllers/guns/*`
//!   at tag `batocera-43.1`, commit `155c2d8`): the names (`ATTRS{name}`
//!   globs) or ids of the raw nodes its `RUN+=` scripts merge into one
//!   virtual gun with `evsieve`, or of the node it marks a gun directly;
//! * by **Main_MiSTer's quirks** (`input.cpp` @ `ac2e102`, lines
//!   5280-5403): the ids (and name or `UNIQ` tags) Main gives
//!   `QUIRK_LIGHTGUN`, `QUIRK_LIGHTGUN_CRT` or `QUIRK_LIGHTGUN_MOUSE` (or
//!   the `lightgun` flag alone), recorded per family ([`GunFamily::main`])
//!   for the MiSTer launch (`mister::light_gun`).
//!
//! Batocera's daemons are not run: its virtual gun is the raw nodes'
//! device here, one gun per USB device (the gun manager groups them), the
//! node aiming at the screen (absolute X and Y) being the gun, never a
//! node Batocera disables ([`GunFamily::not_aiming`]: the gamepad nodes of
//! some guns). The table, its sources, what is kept from Batocera's
//! remapping and the gaps (Wiimote, Steam Deck, the calibration daemons)
//! are in `docs/porting/batocera-input.md` ("Light guns without
//! Batocera's udev rules").
//!
//! | Family | Ids (Main_MiSTer `input.cpp`) | Names (Batocera 43.1 rules) | Border | Main quirk |
//! |---|---|---|---|---|
//! | Sinden | `16c0`/`16d0`: `0f01` `0f02` `0f38` `0f39` (5390-5394) | `Unknown SindenLightgun*` (`99-sinden.rules`:3) | yes (`99-sinden.rules`:7) | `LIGHTGUN` |
//! | `GunCon` 2 | `0b9a:016a` (5300; `99-guncon.rules`:2) | | | `LIGHTGUN_CRT` |
//! | `GunCon` 3 | `0b9a:0800` (5312; `99-guncon3.rules`:2) | | | `LIGHTGUN` |
//! | `GunCon` adapters | `2341:*`, `1209:595a` + `RZordPsGun`; `16d0:127e` + `ReflexPSGun` (5287-5288) | | | `LIGHTGUN` |
//! | X-Gunner | `1209:0001`-`0004` (5324) | `HONGWEIHUA XGUNNER-P[1-4] *` (`99-xgunner-lightguns.rules`:4-7) | | `LIGHTGUN_MOUSE` |
//! | GUN4IR | `2341:8042`-`8049` (5336) | `Arduino LLC GUN4IR Pro Micro P*`, `... Micro P*`, `... P*` (`99-gun4ir.rules`:3-5) | | `LIGHTGUN` |
//! | `OpenFIRE` | `f143:*` + name `OpenFIRE ` (5349) | `OpenFIRE FIRECon P[1-4] *` (`99-openfire-guns.rules`:3-6) | | `LIGHTGUN` |
//! | Blamcon | `3673:0100`-`0103`, `0200`-`0203` (5366) | `Props3D Blamcon Lightgun - P[1-4]*` (`99-blamcon.rules`:3-6) | | `LIGHTGUN` |
//! | Retro Shooter | `0483:5750`-`5753` (5378) | `3AGAME 3A-3H Retro Shooter [1-4]*` (`99-retroshooter-guns.rules`:4-7) | | `LIGHTGUN_MOUSE` |
//! | `AimTrak` | `d209:1601` (5281, `lightgun` flag, no quirk) | `Aimtrak ATRAK Device #*`, `Ultimarc Ultimarc`, `Ultimarc ATRAK Device #*` (`99-Aimtrak_ATRAK.rules`:3-5) | | |
//! | AE lightgun | | `Arduino LLC Arduino Micro*` (`99-aelightgun.rules`:2) | | |
//! | `DolphinBar` | | `HJZ Mayflash Wiimote PC Adapter Mouse` (`99-dolphinbar.rules`:1) | | |
//! | Fusion | | `Fusion Mini P[1-2]*`, `Fusion Piggie [1-4]*` (`99-fusion-lightguns.rules`:3-10) | | |
//! | `OneHit` | | `OneHit OneHit #*` (`99-onehit.rules`:2) | | |
//! | Samco | | `Adafruit ItsyBitsy 32u4 3V 8MHz`; `Arduino LLC Arduino Leonardo` in gun mode (`99-samco-guns.rules`:2-3) | | |

/// A family of light guns (one row of [`FAMILIES`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GunKind {
    Sinden,
    GunCon2,
    GunCon3,
    /// A `GunCon` (PS1) through a `RetroZord` or Reflex Adapt adapter.
    GunConAdapter,
    XGunner,
    Gun4Ir,
    OpenFire,
    Blamcon,
    RetroShooter,
    AimTrak,
    AeLightgun,
    DolphinBar,
    Fusion,
    OneHit,
    Samco,
}

/// How Main_MiSTer drives a gun it recognises (`input.cpp`'s quirks).
/// Every one delivers the aim as the player's joystick analog (`ABS_X` /
/// `ABS_Y` of a device with `lightgun` set, lines 3624-3631).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainQuirk {
    /// `QUIRK_LIGHTGUN`: mouse buttons go to the PS/2 mouse (line 2867),
    /// the other buttons through the joystick map.
    Lightgun,
    /// `QUIRK_LIGHTGUN_CRT`: as [`Self::Lightgun`], off-screen aim held
    /// 50 ms (lines 5966-6018).
    LightgunCrt,
    /// `QUIRK_LIGHTGUN_MOUSE`: the mouse buttons go through the joystick
    /// map too (line 2867), and the trigger (`BTN_MOUSE`) alone gives the
    /// gun a player (line 3066).
    LightgunMouse,
}

/// A text a rule looks for (Main's `strstr`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    /// Anything.
    None,
    /// In the device's name.
    Name(&'static str),
    /// In the device's `UNIQ` or its name.
    UniqOrName(&'static str),
}

/// USB ids recognised as a gun (Main_MiSTer's rules, and Batocera's for
/// the `GunCon`s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdRule {
    pub vendor: u16,
    /// Products, inclusive.
    pub products: (u16, u16),
    pub tag: Tag,
}

/// A Batocera `ATTRS{name}` glob (`*`, `[a-b]`), with the
/// `batocera.conf` key and value it needs, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NameRule {
    pub glob: &'static str,
    pub setting: Option<(&'static str, &'static str)>,
}

/// One family of light guns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GunFamily {
    pub kind: GunKind,
    /// Main_MiSTer's id rules (and Batocera's, when it has id rules).
    pub ids: &'static [IdRule],
    /// Batocera's names of the raw nodes it merges or marks.
    pub names: &'static [NameRule],
    /// Nodes of the device that never aim (Batocera disables them).
    pub not_aiming: &'static [&'static str],
    /// The Sinden border (`ID_INPUT_GUN_NEED_BORDERS`).
    pub need_borders: bool,
    /// Main_MiSTer's quirk for the devices of [`Self::ids`] (`None`: not a
    /// gun for Main, or not one it sets up).
    pub main: Option<MainQuirk>,
}

const fn ids(vendor: u16, first: u16, last: u16) -> IdRule {
    IdRule {
        vendor,
        products: (first, last),
        tag: Tag::None,
    }
}

const fn name(glob: &'static str) -> NameRule {
    NameRule {
        glob,
        setting: None,
    }
}

const ANY: (u16, u16) = (0x0000, 0xffff);

/// Every gun family (see the module documentation for the sources).
pub const FAMILIES: &[GunFamily] = &[
    GunFamily {
        kind: GunKind::Sinden,
        // input.cpp:5389-5403 "Sinden Lightgun (... four different PIDs
        // depending on gun color/config)"
        ids: &[
            ids(0x16c0, 0x0f01, 0x0f02),
            ids(0x16c0, 0x0f38, 0x0f39),
            ids(0x16d0, 0x0f01, 0x0f02),
            ids(0x16d0, 0x0f38, 0x0f39),
        ],
        // 99-sinden.rules:3; its virtual gun needs the border (line 7)
        names: &[name("Unknown SindenLightgun*")],
        not_aiming: &[],
        need_borders: true,
        main: Some(MainQuirk::Lightgun),
    },
    GunFamily {
        kind: GunKind::GunCon2,
        // input.cpp:5299-5309 "Namco GunCon 2"; 99-guncon.rules:2
        ids: &[ids(0x0b9a, 0x016a, 0x016a)],
        names: &[],
        not_aiming: &[],
        need_borders: false,
        main: Some(MainQuirk::LightgunCrt),
    },
    GunFamily {
        kind: GunKind::GunCon3,
        // input.cpp:5311-5321 "Namco GunCon 3"; 99-guncon3.rules:2
        ids: &[ids(0x0b9a, 0x0800, 0x0800)],
        names: &[],
        not_aiming: &[],
        need_borders: false,
        main: Some(MainQuirk::Lightgun),
    },
    GunFamily {
        kind: GunKind::GunConAdapter,
        // input.cpp:5286-5297 "Namco Guncon via Arduino, RetroZord or
        // Reflex Adapt"
        ids: &[
            IdRule {
                vendor: 0x2341,
                products: ANY,
                tag: Tag::UniqOrName("RZordPsGun"),
            },
            IdRule {
                vendor: 0x1209,
                products: (0x595a, 0x595a),
                tag: Tag::UniqOrName("RZordPsGun"),
            },
            IdRule {
                vendor: 0x16d0,
                products: (0x127e, 0x127e),
                tag: Tag::UniqOrName("ReflexPSGun"),
            },
        ],
        names: &[],
        not_aiming: &[],
        need_borders: false,
        main: Some(MainQuirk::Lightgun),
    },
    GunFamily {
        kind: GunKind::XGunner,
        // input.cpp:5323-5333 "X-Gunner Lightgun"
        ids: &[ids(0x1209, 0x0001, 0x0004)],
        // 99-xgunner-lightguns.rules:4-7; the gamepad node is disabled
        // (line 13)
        names: &[name("HONGWEIHUA XGUNNER-P[1-4] *")],
        not_aiming: &["HONGWEIHUA XGUNNER-P[1-4]"],
        need_borders: false,
        main: Some(MainQuirk::LightgunMouse),
    },
    GunFamily {
        kind: GunKind::Gun4Ir,
        // input.cpp:5335-5345 "GUN4IR Lightgun"
        ids: &[ids(0x2341, 0x8042, 0x8049)],
        // 99-gun4ir.rules:3-5
        names: &[
            name("Arduino LLC GUN4IR Pro Micro P*"),
            name("Arduino LLC GUN4IR Micro P*"),
            name("Arduino LLC GUN4IR P*"),
        ],
        not_aiming: &[],
        need_borders: false,
        main: Some(MainQuirk::Lightgun),
    },
    GunFamily {
        kind: GunKind::OpenFire,
        // input.cpp:5347-5363 "OpenFIRE Lightgun": its reserved vendor id
        // and the name prefix
        ids: &[IdRule {
            vendor: 0xf143,
            products: ANY,
            tag: Tag::Name("OpenFIRE "),
        }],
        // 99-openfire-guns.rules:3-6; the gamepad node is disabled
        // (line 9)
        names: &[name("OpenFIRE FIRECon P[1-4] *")],
        not_aiming: &["OpenFIRE FIRECon P[1-4]"],
        need_borders: false,
        main: Some(MainQuirk::Lightgun),
    },
    GunFamily {
        kind: GunKind::Blamcon,
        // input.cpp:5365-5375 "Blamcon Lightgun"
        ids: &[ids(0x3673, 0x0100, 0x0103), ids(0x3673, 0x0200, 0x0203)],
        // 99-blamcon.rules:3-6
        names: &[name("Props3D Blamcon Lightgun - P[1-4]*")],
        not_aiming: &[],
        need_borders: false,
        main: Some(MainQuirk::Lightgun),
    },
    GunFamily {
        kind: GunKind::RetroShooter,
        // input.cpp:5377-5387 "Retroshooter"
        ids: &[ids(0x0483, 0x5750, 0x5753)],
        // 99-retroshooter-guns.rules:4-7; the gamepad node is disabled
        // (line 14)
        names: &[name("3AGAME 3A-3H Retro Shooter [1-4]*")],
        not_aiming: &["3AGAME 3A-3H Retro Shooter [1-4]"],
        need_borders: false,
        main: Some(MainQuirk::LightgunMouse),
    },
    GunFamily {
        kind: GunKind::AimTrak,
        // input.cpp:5280-5284 "Ultimarc lightgun": the `lightgun` flag
        // (aim as the joystick analog), no quirk: its trigger stays a
        // mouse button, Main does not count it a gun (input_has_lightgun)
        ids: &[ids(0xd209, 0x1601, 0x1601)],
        // 99-Aimtrak_ATRAK.rules:3-5 (three firmware names)
        names: &[
            name("Aimtrak ATRAK Device #*"),
            name("Ultimarc Ultimarc"),
            name("Ultimarc ATRAK Device #*"),
        ],
        not_aiming: &[],
        need_borders: false,
        main: None,
    },
    GunFamily {
        kind: GunKind::AeLightgun,
        ids: &[],
        // 99-aelightgun.rules:2
        names: &[name("Arduino LLC Arduino Micro*")],
        not_aiming: &[],
        need_borders: false,
        main: None,
    },
    GunFamily {
        kind: GunKind::DolphinBar,
        ids: &[],
        // 99-dolphinbar.rules:1: the node itself is the gun
        names: &[name("HJZ Mayflash Wiimote PC Adapter Mouse")],
        not_aiming: &[],
        need_borders: false,
        main: None,
    },
    GunFamily {
        kind: GunKind::Fusion,
        ids: &[],
        // 99-fusion-lightguns.rules:3-10; the Piggie's gamepad node is
        // disabled (line 14)
        names: &[name("Fusion Mini P[1-2]*"), name("Fusion Piggie [1-4]*")],
        not_aiming: &["Fusion Piggie [1-4]"],
        need_borders: false,
        main: None,
    },
    GunFamily {
        kind: GunKind::OneHit,
        ids: &[],
        // 99-onehit.rules:2
        names: &[name("OneHit OneHit #*")],
        not_aiming: &[],
        need_borders: false,
        main: None,
    },
    GunFamily {
        kind: GunKind::Samco,
        ids: &[],
        // 99-samco-guns.rules:2-3
        names: &[
            // Batocera bug fixed: `virtual-samco-gun-status` reads the
            // mode into SAMCOGUNMODE but tests SAMCOGUN, so a Leonardo was
            // never a gun; it is one when its mode is `gun`, as the script
            // means
            NameRule {
                glob: "Arduino LLC Arduino Leonardo",
                setting: Some(("controllers.samco-guns.mode", "gun")),
            },
            name("Adafruit ItsyBitsy 32u4 3V 8MHz"),
        ],
        not_aiming: &[],
        need_borders: false,
        main: None,
    },
];

/// What the kernel says of an input device (its `uevent`): what the
/// table matches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputDevice {
    pub vendor: u16,
    pub product: u16,
    pub name: String,
    pub uniq: String,
    /// Absolute X and Y axes.
    pub abs_xy: bool,
}

impl InputDevice {
    /// Parses an input device's `uevent` (`PRODUCT=bus/vendor/product/
    /// version` in hexadecimal, `NAME="..."`, `UNIQ="..."`, `ABS=` the
    /// absolute axes' bitmap, words in hexadecimal, the lowest last).
    #[must_use]
    pub fn parse(uevent: &str) -> Self {
        let mut device = Self::default();
        for line in uevent.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let unquoted = || value.trim().trim_matches('"').to_owned();
            match key {
                "PRODUCT" => {
                    let mut parts = value
                        .trim()
                        .split('/')
                        .map(|p| u16::from_str_radix(p, 16).unwrap_or(0));
                    let _bus = parts.next();
                    device.vendor = parts.next().unwrap_or(0);
                    device.product = parts.next().unwrap_or(0);
                }
                "NAME" => device.name = unquoted(),
                "UNIQ" => device.uniq = unquoted(),
                "ABS" => {
                    device.abs_xy = value
                        .split_whitespace()
                        .last()
                        .and_then(|w| u64::from_str_radix(w, 16).ok())
                        .is_some_and(|bits| bits & 0b11 == 0b11);
                }
                _ => {}
            }
        }
        device
    }
}

/// A device recognised as a gun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GunMatch {
    pub family: &'static GunFamily,
    /// Recognised by Main_MiSTer's ids: Main applies the family's quirk.
    pub by_main_ids: bool,
    /// The node can be the gun: absolute X and Y, not a node Batocera
    /// disables.
    pub aims: bool,
}

impl GunMatch {
    /// The quirk Main_MiSTer gives the device, if any.
    #[must_use]
    pub fn main_quirk(&self) -> Option<MainQuirk> {
        self.family.main.filter(|_| self.by_main_ids)
    }
}

impl IdRule {
    fn matches(&self, device: &InputDevice) -> bool {
        device.vendor == self.vendor
            && (self.products.0..=self.products.1).contains(&device.product)
            && match self.tag {
                Tag::None => true,
                Tag::Name(tag) => device.name.contains(tag),
                Tag::UniqOrName(tag) => device.uniq.contains(tag) || device.name.contains(tag),
            }
    }
}

/// The family of `device`, if it is a gun's node; `setting` reads a
/// `batocera.conf` key (only for a name rule needing one).
#[must_use]
pub fn find(device: &InputDevice, setting: impl Fn(&str) -> String) -> Option<GunMatch> {
    FAMILIES.iter().find_map(|family| {
        let by_main_ids = family.ids.iter().any(|r| r.matches(device));
        let by_name = || {
            family.names.iter().any(|r| {
                glob_match(r.glob, &device.name)
                    && r.setting.is_none_or(|(key, value)| setting(key) == value)
            })
        };
        (by_main_ids || by_name()).then(|| GunMatch {
            family,
            by_main_ids,
            aims: device.abs_xy
                && !family
                    .not_aiming
                    .iter()
                    .any(|g| glob_match(g, &device.name)),
        })
    })
}

/// Whether `vendor:product` are a Sinden's USB ids (Main_MiSTer's rule,
/// [`FAMILIES`]): every event node of the gun has them (its mouse,
/// keyboard and joystick interfaces).
#[must_use]
pub fn is_sinden_ids(vendor: u16, product: u16) -> bool {
    let device = InputDevice {
        vendor,
        product,
        ..InputDevice::default()
    };
    FAMILIES
        .iter()
        .filter(|f| f.kind == GunKind::Sinden)
        .any(|f| f.ids.iter().any(|r| r.matches(&device)))
}

/// How a Sinden reports itself, the driver's `Joystick` key (per player:
/// `JoystickP2`), sent to the gun at the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SindenMode {
    /// Sinden's default: the position on its absolute mouse (0 to 32767),
    /// the buttons as mouse buttons and keyboard keys (`Button*` keys:
    /// trigger left click, pump and front left right click, front right
    /// middle click, rear left `1`, rear right `5`, the d-pad the arrows).
    MouseKeyboard,
    /// The position on its joystick's X and Y (0 to 65535), the buttons as
    /// joystick buttons 1 to 10 (`JoystickModeButton*` keys, see
    /// [`SINDEN_JOYSTICK_BUTTONS`]).
    Joystick,
}

/// What a Sinden button does, by its role in MiSTerStation and in
/// Main_MiSTer's maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SindenButton {
    Trigger,
    /// The trigger pulled off screen, and the pump action.
    TriggerOffscreen,
    FrontLeft,
    FrontRight,
    RearLeft,
    RearRight,
    Up,
    Down,
    Left,
    Right,
}

/// The evdev codes of a Sinden in joystick mode with Sinden's default
/// `JoystickModeButton*` keys (joystick button `N` is `0x11f + N`, checked
/// on the board on 2026-11-23): buttons 1 to 10.
pub const SINDEN_JOYSTICK_BUTTONS: [(u16, SindenButton); 10] = [
    (0x120, SindenButton::Trigger),
    (0x121, SindenButton::TriggerOffscreen),
    (0x122, SindenButton::FrontLeft),
    (0x123, SindenButton::FrontRight),
    (0x124, SindenButton::RearLeft),
    (0x125, SindenButton::RearRight),
    (0x126, SindenButton::Up),
    (0x127, SindenButton::Down),
    (0x128, SindenButton::Left),
    (0x129, SindenButton::Right),
];

/// The button of a Sinden's joystick-mode code, if it is one.
#[must_use]
pub fn sinden_joystick_button(code: u16) -> Option<SindenButton> {
    SINDEN_JOYSTICK_BUTTONS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|&(_, b)| b)
}

/// udev's glob (`fnmatch`) for the patterns of the rules: `*` any text,
/// `[a-b]` one character of a range, any other character itself.
#[must_use]
pub fn glob_match(glob: &str, text: &str) -> bool {
    let (glob, text) = (glob.as_bytes(), text.as_bytes());
    // the classic two-pointer match, backtracking to the last `*`
    let (mut g, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if g < glob.len() {
            match glob[g] {
                b'*' => {
                    star = Some((g, t));
                    g += 1;
                    continue;
                }
                b'[' if glob.len() >= g + 5 && glob[g + 2] == b'-' && glob[g + 4] == b']' => {
                    if (glob[g + 1]..=glob[g + 3]).contains(&text[t]) {
                        g += 5;
                        t += 1;
                        continue;
                    }
                }
                c if c == text[t] => {
                    g += 1;
                    t += 1;
                    continue;
                }
                _ => {}
            }
        }
        match star {
            Some((sg, st)) => {
                g = sg + 1;
                t = st + 1;
                star = Some((sg, st + 1));
            }
            None => return false,
        }
    }
    glob[g..].iter().all(|&c| c == b'*')
}

#[cfg(test)]
mod tests;
