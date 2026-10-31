//! Port of `es-app/src/PlatformId.{h,cpp}` (`PlatformIds`): the platforms
//! a system can declare in `es_systems.cfg` (`<platform>`), used by the
//! scrapers and for MAME name translation.

/// `PlatformIds::PlatformId` (same numbering as ES).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u32)]
pub enum PlatformId {
    PlatformUnknown = 0,

    Threedo, // name can't start with a constant
    Amiga,
    AmstradCpc,
    AppleIi,
    Arcade,
    Atari800,
    Atari2600,
    Atari5200,
    Atari7800,
    AtariLynx,
    AtariSt, // Atari ST/STE/Falcon
    AtariJaguar,
    AtariJaguarCd,
    AtariXe,
    BbcMicro,
    Colecovision,
    Commodore64,
    Daphne,
    Intellivision,
    MacOs,
    Xbox,
    Xbox360,
    Msx,
    Neogeo,
    NeogeoCd,
    NeogeoPocket,
    NeogeoPocketColor,
    Nintendo3ds,
    Nintendo64,
    NintendoDs,
    FamicomDiskSystem,
    NintendoEntertainmentSystem,
    NintendoPokemonMini,
    FairchildChannelf,
    GameBoy,
    GameBoyAdvance,
    GameBoyColor,
    NintendoGamecube,
    NintendoWii,
    NintendoWiiU,
    NintendoVirtualBoy,
    NintendoGameAndWatch,
    NintendoSwitch,
    Openbor,
    Pc,
    Sega32x,
    SegaCd,
    SegaDreamcast,
    SegaGameGear,
    SegaGenesis,
    SegaMasterSystem,
    SegaMegaDrive,
    SegaSaturn,
    SegaSg1000,
    SamCoupe,
    Playstation,
    Playstation2,
    Playstation3,
    Playstation4,
    PlaystationVita,
    PlaystationPortable,
    SuperNintendo,
    Scummvm,
    SharpX1,
    SharpX6800,
    Solarus,
    Pico8,
    Tic80,
    ThomsonMoto,
    NecPc8801,
    NecPc9801,
    Turbografx16, // (aka PC Engine) HuCards only
    TurbografxCd, // (aka PC Engine) CD-ROMs only
    NecPcfx,
    Wonderswan,
    WonderswanColor,
    ZxSpectrum,
    Zx81Sinclar,
    VideopacOdyssey2,
    Vectrex,
    Trs80ColorComputer,
    Tandy,
    Ti99,
    Dragon32,
    Zmachine,
    Fmtowns,

    PlatformIgnore, // do not allow scraping for this system
    PlatformCount,
}

use PlatformId::*;

/// Every id in numbering order (`(PlatformId)i`).
const ALL: [PlatformId; PlatformCount as usize + 1] = [
    PlatformUnknown,
    Threedo,
    Amiga,
    AmstradCpc,
    AppleIi,
    Arcade,
    Atari800,
    Atari2600,
    Atari5200,
    Atari7800,
    AtariLynx,
    AtariSt,
    AtariJaguar,
    AtariJaguarCd,
    AtariXe,
    BbcMicro,
    Colecovision,
    Commodore64,
    Daphne,
    Intellivision,
    MacOs,
    Xbox,
    Xbox360,
    Msx,
    Neogeo,
    NeogeoCd,
    NeogeoPocket,
    NeogeoPocketColor,
    Nintendo3ds,
    Nintendo64,
    NintendoDs,
    FamicomDiskSystem,
    NintendoEntertainmentSystem,
    NintendoPokemonMini,
    FairchildChannelf,
    GameBoy,
    GameBoyAdvance,
    GameBoyColor,
    NintendoGamecube,
    NintendoWii,
    NintendoWiiU,
    NintendoVirtualBoy,
    NintendoGameAndWatch,
    NintendoSwitch,
    Openbor,
    Pc,
    Sega32x,
    SegaCd,
    SegaDreamcast,
    SegaGameGear,
    SegaGenesis,
    SegaMasterSystem,
    SegaMegaDrive,
    SegaSaturn,
    SegaSg1000,
    SamCoupe,
    Playstation,
    Playstation2,
    Playstation3,
    Playstation4,
    PlaystationVita,
    PlaystationPortable,
    SuperNintendo,
    Scummvm,
    SharpX1,
    SharpX6800,
    Solarus,
    Pico8,
    Tic80,
    ThomsonMoto,
    NecPc8801,
    NecPc9801,
    Turbografx16,
    TurbografxCd,
    NecPcfx,
    Wonderswan,
    WonderswanColor,
    ZxSpectrum,
    Zx81Sinclar,
    VideopacOdyssey2,
    Vectrex,
    Trs80ColorComputer,
    Tandy,
    Ti99,
    Dragon32,
    Zmachine,
    Fmtowns,
    PlatformIgnore,
    PlatformCount,
];

/// `PlatformNames[PLATFORM_COUNT + 1]`.
const PLATFORM_NAMES: [&str; PlatformCount as usize + 1] = [
    "unknown", // nothing set
    "3do",
    "amiga",
    "amstradcpc",
    "apple2",
    "arcade",
    "atari800",
    "atari2600",
    "atari5200",
    "atari7800",
    "atarilynx",
    "atarist",
    "atarijaguar",
    "atarijaguarcd",
    "atarixe",
    "bbcmicro",
    "colecovision",
    "c64", // commodore 64
    "daphne",
    "intellivision",
    "macintosh",
    "xbox",
    "xbox360",
    "msx",
    "neogeo",
    "neogeocd",
    "ngp",          // neo geo pocket
    "ngpc",         // neo geo pocket color
    "n3ds",         // nintendo 3DS
    "n64",          // nintendo 64
    "nds",          // nintendo DS
    "fds",          // Famicom Disk System
    "nes",          // nintendo entertainment system
    "pokemini",
    "channelf", // Fairchild ChannelF
    "gb",       // game boy
    "gba",      // game boy advance
    "gbc",      // game boy color
    "gc",       // gamecube
    "wii",
    "wiiu",
    "virtualboy",
    "gameandwatch",
    "switch", // Nintendo Switch
    "openbor",
    "pc",
    "sega32x",
    "segacd",
    "dreamcast",
    "gamegear",
    "genesis",      // sega genesis
    "mastersystem", // sega master system
    "megadrive",    // sega megadrive
    "saturn",       // sega saturn
    "sg-1000",
    "samcoupe",
    "psx",
    "ps2",
    "ps3",
    "ps4",
    "psvita",
    "psp",  // playstation portable
    "snes", // super nintendo entertainment system
    "scummvm",
    "x1",
    "x68000",
    "solarus",
    "pico8",
    "tic80",
    "moto",       // Thomson MO/TO
    "pc88",       // NEC PC-8801
    "pc98",       // NEC PC-9801
    "pcengine",   // (aka turbografx-16) HuCards only
    "pcenginecd", // (aka turbografx-16) CD-ROMs only
    "pcfx",
    "wonderswan",
    "wonderswancolor",
    "zxspectrum",
    "zx81",
    "videopac",
    "vectrex",
    "trs-80",
    "coco",
    "ti99",
    "dragon32",
    "zmachine",
    "fmtowns",
    "ignore", // do not allow scraping for this system
    "invalid",
];

/// `getPlatformId(const char* str)`: exact (case-sensitive) name match,
/// `PlatformUnknown` when none (`"invalid"` is never matched).
pub fn get_platform_id(str: &str) -> PlatformId {
    for i in 1..PlatformCount as usize {
        if PLATFORM_NAMES[i] == str {
            return ALL[i];
        }
    }

    PlatformUnknown
}

/// `getPlatformName(PlatformId id)`.
pub fn get_platform_name(id: PlatformId) -> &'static str {
    PLATFORM_NAMES[id as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        for (i, id) in ALL.iter().enumerate() {
            assert_eq!(*id as usize, i);
        }
        assert_eq!(PlatformCount as u32, 88);
    }

    #[test]
    fn names_round_trip() {
        assert_eq!(get_platform_id("snes"), SuperNintendo);
        assert_eq!(get_platform_id("arcade"), Arcade);
        assert_eq!(get_platform_id("neogeo"), Neogeo);
        assert_eq!(get_platform_id("ignore"), PlatformIgnore);
        assert_eq!(get_platform_id("fmtowns"), Fmtowns);
        for id in &ALL[1..PlatformCount as usize] {
            assert_eq!(get_platform_id(get_platform_name(*id)), *id);
        }
        assert_eq!(get_platform_name(PlatformUnknown), "unknown");
        assert_eq!(get_platform_name(PlatformCount), "invalid");
    }

    #[test]
    fn unknown_names() {
        // case-sensitive, and the sentinels are never matched
        assert_eq!(get_platform_id("SNES"), PlatformUnknown);
        assert_eq!(get_platform_id(""), PlatformUnknown);
        assert_eq!(get_platform_id("unknown"), PlatformUnknown);
        assert_eq!(get_platform_id("invalid"), PlatformUnknown);
    }
}
