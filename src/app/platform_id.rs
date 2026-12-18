//! Port of `es-app/src/PlatformId.{h,cpp}` (`PlatformIds`): the platforms
//! a system can declare in `es_systems.cfg` (`<platform>`), used by the
//! scrapers and for MAME name translation.
//!
//! Batocera's extended platform list (D32) is added without changing ES's:
//! ES's ids keep their numbers (`PlatformCount` is still ES's count) and
//! the platforms only Batocera knows are numbered after it; ES's names
//! keep their ids and their exact, case-sensitive match
//! ([`get_platform_id`]), Batocera's names are looked up after them, and
//! [`get_platform_id_ignore_case`] is Batocera's lower-cased lookup used
//! for `es_systems.cfg`. [`ARCADE_SYSTEMS`] is Batocera's table of arcade
//! boards (ScreenScraper system ids).

/// `PlatformIds::PlatformId` (same numbering as ES, Batocera's additions
/// after `PlatformCount`).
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

    // Batocera's platforms ES does not have (numbered after ES's count)
    Actionmax,
    Msx2,
    Msx2Plus,
    MsxTurboR,
    Nintendo64DiskDrive,
    SuperGameBoy,
    SegaChihiro,
    SegaPico,
    Quake,
    Supergrafx,
    Amigacd32,
    Amigacdtv,
    Atomiswave,
    Cavestory,
    Gx4000,
    Lutro,
    Moonlight,
    Mrboom,
    Sonic,
    Cannonball,
    Naomi,
    Prboom,
    Satellaview,
    Sufamiturbo,
    Model3,
    Imageviewer,
    Gp32,
    VtechSocrates,
    Visualpinball,
    Futurepinball,
    PioneerLaseractive,
    J2me,
    ElektronikaBk,
    Oricatmos,
    Uzebox,
    Apple2gs,
    Spectravideo,
    Palmos,
    WataraSupervision,
    Vic20,
    CassetteVision,
    SuperCassetteVision,
    Easyrpg,
    CommodorePet,
    CommodorePlus4,
    Commodore16,
    AcornAtom,
    AcornElectron,
    NokiaNgage,
    Astrocade,
    Archimedes,
    Adam,
    PhilipsCdi,
    SuperNintendoMsu1,
    FujitsuFm7,
    CasioPv1000,
    CasioLoopy,
    TigerGamecom,
    EntexAdventureVision,
    EmersonArcadia2001,
    LcdGames,
    VtechCreativision,
    VtechVsmile,
    Arduboy,
    Vc4000,
    Gamate,
    HartungGameMaster,
    CreatonicMegaDuck,
    FuntechSuperACan,
    TomyTutor,
    ApfMp1000,
    CamputerLynx,
    EpochGamepocket,
    Wasm4,
    Vircon32,
    TandyVis,
    Lowresnx,
    Teknoparrot,

    // not Batocera's (ES-DE's names): the Windows platforms ScreenScraper
    // keeps apart from DOS, for the `windows` system of the ao486 MGL
    // collections
    Windows,
    Windows3x,

    // not ES's nor Batocera's: the machines of MiSTer's cores no frontend
    // names (MiSTerStation's names, MAME's short names where it has one),
    // see `MISTERSTATION_NAMES`
    Att3b1,             // AT&T UNIX PC
    DecAlphaStation,    // DEC AlphaStation
    Altair8800,         // MITS Altair 8800
    AmstradPcw,         // Amstrad PCW
    Apogee,             // Apogee BK-01
    Apple1,             // Apple I
    Apple3,             // Apple III
    MattelAquarius,     // Mattel Aquarius
    BbcBridgeCompanion, // BBC Bridge Companion
    BasicMasterJr,      // Hitachi Basic Master Jr.
    BasicMasterL3,      // Hitachi Basic Master Level 3
    Commodore128,       // Commodore 128
    CommodoreCbm2,      // Commodore CBM-II
    ColourGenie,        // EACA Colour Genie
    Chip8,              // CHIP-8
    Edsac,              // EDSAC
    TatungEinstein,     // Tatung Einstein
    Enterprise,         // Enterprise 64/128
    Exl100,             // Exelvision EXL 100
    Galaksija,          // Galaksija
    GameKing,           // TimeTop GameKing
    Homelab,            // Homelab
    Hp9000,             // HP 9000
    Interact,           // Interact
    Iq151,              // IQ 151
    Jr100,              // Panasonic JR-100
    JupiterAce,         // Jupiter Ace
    Laser310,           // VTech Laser 310
    Laser500,           // VTech Laser 500
    AppleLisa,          // Apple Lisa
    TandyMc10,          // Tandy MC-10
    MemotechMtx,        // Memotech MTX
    MultiComp,          // MultiComp
    MyVision,           // Nichibutsu My Vision
    SharpMz2500,        // Sharp MZ-2500
    Neon,               // Soyuz-Neon
    NextComputer,       // NeXT
    Orao,               // Orao
    Osborne,            // Osborne 1
    P2000t,             // Philips P2000T
    Pasopia7,           // Toshiba Pasopia 7
    NecPc6001,          // NEC PC-6001
    NecPc8001,          // NEC PC-8001
    IbmPcjr,            // IBM PCjr
    Pdp1,               // DEC PDP-1
    BandaiPippin,       // Bandai Pippin
    Pmd85,              // Tesla PMD 85
    PocketChallengeV2,  // Benesse Pocket Challenge V2
    PocketStation,      // Sony PocketStation
    CasioPv2000,        // Casio PV-2000
    SinclairQl,         // Sinclair QL
    IbmRs6000,          // IBM RS/6000
    BandaiRx78,         // Bandai RX-78
    SgiIndy,            // SGI Indy
    SharpMz,            // Sharp MZ
    SonySmc777,         // Sony SMC-777
    SordM5,             // Sord M5
    Specialist,         // Specialist
    RcaStudio2,         // RCA Studio II
    SunWorkstation,     // Sun workstations
    SuperVision8000,    // Bandai Super Vision 8000
    Tamagotchi,         // Bandai Tamagotchi
    Tandy1000,          // Tandy 1000
    Tk2000,             // Microdigital TK2000
    TsConf,             // TS-Config
    Uk101,              // Compukit UK101
    Uknc,               // Elektronika UKNC
    Vector06c,          // Vector-06C
    PhilipsVg5000,      // Philips VG5000
    VideoBrain,         // VideoBrain
    SymbolicsXl1200,    // Symbolics XL1200
}

use PlatformId::*;

/// Every id in numbering order (`(PlatformId)i`).
pub const ALL: [PlatformId; PlatformCount as usize + 1] = [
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
    "ngp",  // neo geo pocket
    "ngpc", // neo geo pocket color
    "n3ds", // nintendo 3DS
    "n64",  // nintendo 64
    "nds",  // nintendo DS
    "fds",  // Famicom Disk System
    "nes",  // nintendo entertainment system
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

/// Batocera's platform names ES does not have, sorted by name (byte
/// order, checked by a test). The first name of each Batocera-only id is
/// its [`get_platform_name`]; the others are aliases, some of them of ES's
/// ids (`megacd`, `jaguar`, `xegs`...). Not reproduced: Batocera maps
/// `bbcmicro` to a second BBC Micro id (ES's name keeps ES's id).
/// `windows` is not Batocera's alias of Moonlight but an id of its own
/// (with `windows3x`, ES-DE's names), scraped as Moonlight is on
/// Batocera (ScreenScraper's "PC Windows", IGDB's and HFSDB's Windows),
/// on every installation (see `docs/porting/mister-mgl.md`).
const BATOCERA_NAMES: &[(&str, PlatformId)] = &[
    ("3ds", Nintendo3ds),
    ("actionmax", Actionmax),
    ("adam", Adam),
    ("advision", EntexAdventureVision),
    ("amigacd32", Amigacd32),
    ("amigacdtv", Amigacdtv),
    ("apfm1000", ApfMp1000),
    ("apple2gs", Apple2gs),
    ("arcadia", EmersonArcadia2001),
    ("archimedes", Archimedes),
    ("arduboy", Arduboy),
    ("astrocade", Astrocade),
    ("astrocde", Astrocade),
    ("atom", AcornAtom),
    ("atomiswave", Atomiswave),
    ("bbc", BbcMicro),
    ("bk", ElektronikaBk),
    ("c16", Commodore16),
    ("c20", Vic20),
    ("camplynx", CamputerLynx),
    ("cannonball", Cannonball),
    ("cassettevision", CassetteVision),
    ("cavestory", Cavestory),
    ("cdi", PhilipsCdi),
    ("chihiro", SegaChihiro),
    ("cpet", CommodorePet),
    ("cplus4", CommodorePlus4),
    ("creativision", VtechCreativision),
    ("crvision", VtechCreativision),
    ("easyrpg", Easyrpg),
    ("electron", AcornElectron),
    ("fm7", FujitsuFm7),
    ("fpinball", Futurepinball),
    ("gamate", Gamate),
    ("gamecom", TigerGamecom),
    ("gamepock", EpochGamepocket),
    ("gb2players", GameBoy),
    ("gbc2players", GameBoyColor),
    ("gmaster", HartungGameMaster),
    ("gp32", Gp32),
    ("gx4000", Gx4000),
    ("imageviewer", Imageviewer),
    ("j2me", J2me),
    ("jaguar", AtariJaguar),
    ("laseractive", PioneerLaseractive),
    ("lcdgames", LcdGames),
    ("loopy", CasioLoopy),
    ("lowresnx", Lowresnx),
    ("lutro", Lutro),
    ("megacd", SegaCd),
    ("megaduck", CreatonicMegaDuck),
    ("model3", Model3),
    ("moonlight", Moonlight),
    ("mrboom", Mrboom),
    ("msx2", Msx2),
    ("msx2+", Msx2Plus),
    ("msx2turbor", MsxTurboR),
    ("multivision", SegaSg1000),
    ("n64dd", Nintendo64DiskDrive),
    ("naomi", Naomi),
    ("ngage", NokiaNgage),
    ("o2em", VideopacOdyssey2),
    ("odyssey2", VideopacOdyssey2),
    ("oric", Oricatmos),
    ("oricatmos", Oricatmos),
    ("palm", Palmos),
    ("pcarcade", Teknoparrot),
    ("pet", CommodorePet),
    ("pico", SegaPico),
    ("prboom", Prboom),
    ("pv1000", CasioPv1000),
    ("satellaview", Satellaview),
    ("scv", SuperCassetteVision),
    ("sg1000", SegaSg1000),
    ("sgb", SuperGameBoy),
    ("snes-msu1", SuperNintendoMsu1),
    ("socrates", VtechSocrates),
    ("sonicretro", Sonic),
    ("spectravideo", Spectravideo),
    ("sufami", Sufamiturbo),
    ("supergrafx", Supergrafx),
    ("supervision", WataraSupervision),
    ("supracan", FuntechSuperACan),
    ("teknoparrot", Teknoparrot),
    ("thomson", ThomsonMoto),
    ("ti99_4a", Ti99),
    ("tutor", TomyTutor),
    ("tyrquake", Quake),
    ("uzebox", Uzebox),
    ("vc4000", Vc4000),
    ("vic20", Vic20),
    ("vircon32", Vircon32),
    ("vis", TandyVis),
    ("vpinball", Visualpinball),
    ("vsmile", VtechVsmile),
    ("wasm4", Wasm4),
    ("watara", WataraSupervision),
    ("windows", Windows),
    ("windows3x", Windows3x),
    ("xegs", AtariXe),
];

/// MiSTerStation's platform names, sorted by name (byte order, checked by
/// a test), looked up after ES's and Batocera's: the machines of MiSTer's
/// cores no other frontend names (the systems of
/// `resources/mister/es_systems.cfg`, see
/// `docs/research/mister-system-libraries.md`), and two aliases of known
/// ids that the MiSTer systems use (`cdimono1` and `sv328`, ES-DE's and
/// RetroPie's names of the CD-i and the Spectravideo). The first name of
/// each id is its [`get_platform_name`].
const MISTERSTATION_NAMES: &[(&str, PlatformId)] = &[
    ("3b1", Att3b1),
    ("alphastation", DecAlphaStation),
    ("altair8800", Altair8800),
    ("amstradpcw", AmstradPcw),
    ("apogee", Apogee),
    ("apple1", Apple1),
    ("apple3", Apple3),
    ("aquarius", MattelAquarius),
    ("bbcbridge", BbcBridgeCompanion),
    ("bmjr", BasicMasterJr),
    ("bml3", BasicMasterL3),
    ("c128", Commodore128),
    ("cbm2", CommodoreCbm2),
    ("cdimono1", PhilipsCdi),
    ("cgenie", ColourGenie),
    ("chip8", Chip8),
    ("edsac", Edsac),
    ("einstein", TatungEinstein),
    ("enterprise", Enterprise),
    ("exl100", Exl100),
    ("galaksija", Galaksija),
    ("gameking", GameKing),
    ("homelab", Homelab),
    ("hp9000", Hp9000),
    ("interact", Interact),
    ("iq151", Iq151),
    ("jr100", Jr100),
    ("jupace", JupiterAce),
    ("laser310", Laser310),
    ("laser500", Laser500),
    ("lisa", AppleLisa),
    ("mc10", TandyMc10),
    ("mtx", MemotechMtx),
    ("multicomp", MultiComp),
    ("myvision", MyVision),
    ("mz2500", SharpMz2500),
    ("neon", Neon),
    ("next", NextComputer),
    ("orao", Orao),
    ("osborne", Osborne),
    ("p2000t", P2000t),
    ("pasopia7", Pasopia7),
    ("pc6001", NecPc6001),
    ("pc8001", NecPc8001),
    ("pcjr", IbmPcjr),
    ("pdp1", Pdp1),
    ("pippin", BandaiPippin),
    ("pmd85", Pmd85),
    ("pocketchallengev2", PocketChallengeV2),
    ("pocketstation", PocketStation),
    ("pv2000", CasioPv2000),
    ("ql", SinclairQl),
    ("rs6000", IbmRs6000),
    ("rx78", BandaiRx78),
    ("sgiindy", SgiIndy),
    ("sharpmz", SharpMz),
    ("smc777", SonySmc777),
    ("sordm5", SordM5),
    ("specialist", Specialist),
    ("studio2", RcaStudio2),
    ("sun", SunWorkstation),
    ("sv328", Spectravideo),
    ("sv8000", SuperVision8000),
    ("tamagotchi", Tamagotchi),
    ("tandy1000", Tandy1000),
    ("tk2000", Tk2000),
    ("tsconf", TsConf),
    ("uk101", Uk101),
    ("uknc", Uknc),
    ("vector06c", Vector06c),
    ("vg5000", PhilipsVg5000),
    ("videobrain", VideoBrain),
    ("xl1200", SymbolicsXl1200),
];

/// `getPlatformId(const char* str)`: exact (case-sensitive) name match,
/// `PlatformUnknown` when none (`"invalid"` is never matched). ES's names
/// first (ES's result for every name ES knows), then Batocera's.
pub fn get_platform_id(str: &str) -> PlatformId {
    for i in 1..PlatformCount as usize {
        if PLATFORM_NAMES[i] == str {
            return ALL[i];
        }
    }

    BATOCERA_NAMES
        .binary_search_by(|(name, _)| (*name).cmp(str))
        .map(|i| BATOCERA_NAMES[i].1)
        .or_else(|_| {
            MISTERSTATION_NAMES
                .binary_search_by(|(name, _)| (*name).cmp(str))
                .map(|i| MISTERSTATION_NAMES[i].1)
        })
        .unwrap_or(PlatformUnknown)
}

/// Batocera's `getPlatformId`: the name is matched lower-cased (`NES` is
/// `nes`). Used for the `<platform>` lists of `es_systems.cfg`.
pub fn get_platform_id_ignore_case(str: &str) -> PlatformId {
    match get_platform_id(str) {
        PlatformUnknown if str.bytes().any(|b| b.is_ascii_uppercase()) => {
            get_platform_id(&str.to_ascii_lowercase())
        }
        id => id,
    }
}

/// `getPlatformName(PlatformId id)`.
pub fn get_platform_name(id: PlatformId) -> &'static str {
    if id <= PlatformCount {
        return PLATFORM_NAMES[id as usize];
    }

    // a Batocera-only id: its first name; else MiSTerStation's
    BATOCERA_NAMES
        .iter()
        .chain(MISTERSTATION_NAMES)
        .find(|(_, i)| *i == id)
        .map_or("unknown", |(name, _)| name)
}

/// Batocera's `ArcadeSystems`: arcade boards by ScreenScraper system id,
/// as `(id, short name, display name)`, sorted by id.
pub const ARCADE_SYSTEMS: &[(u16, &str, &str)] = &[
    (6, "cps1", "CPS-1"),
    (7, "cps2", "CPS-2"),
    (8, "cps3", "CPS-3"),
    (35, "aae", "Another Arcade Emulator"),
    (47, "cave", "Cave"),
    (49, "daphne", "Daphne"),
    (53, "atomiswave", "Atomiswave"),
    (54, "model2", "Sega Model 2"),
    (55, "model3", "Sega Model 3"),
    (56, "naomi", "Naomi"),
    (68, "neogeomvs", "Neo-Geo MVS"), // MVS
    (69, "segastv", "Sega ST-V"),
    (112, "taitox", "Taito Type X"),
    (142, "neogeo", "Neo-Geo"),
    (147, "sega", "Sega"),
    (148, "irem", "Irem"),
    (149, "seta", "Seta"),
    (150, "midway", "Midway"),
    (151, "capcom", "Capcom"),
    (152, "eighting", "Eighting/Raizing"),
    (153, "tecmo", "Tecmo"),
    (154, "snk", "SNK"),
    (155, "namco", "Namco"),
    (156, "namco22", "Namco System 22"),
    (157, "taito", "Taito"),
    (158, "konami", "Konami"),
    (159, "jaleco", "Jaleco"),
    (160, "atari", "Atari"),
    (161, "nintendo", "Nintendo"),
    (162, "dataeast", "Data East"),
    (163, "nmk", "NMK"),
    (164, "sammy", "Sammy"),
    (165, "exidy", "Exidy"),
    (166, "acclaim", "Acclaim"),
    (167, "psikyo", "Psikyo"),
    (169, "technos", "Technos"),
    (170, "alg", "American Laser Games"),
    (173, "dynax", "Dynax"),
    (174, "kaneko", "Kaneko"),
    (175, "vsc", "Video System Co."),
    (176, "igs", "IGS"),
    (177, "comad", "Comad"),
    (178, "amcoe", "Amcoe"),
    (179, "centurye", "Century Electronics"),
    (180, "nichibutsu", "Nichibutsu"),
    (181, "visco", "Visco"),
    (182, "alphadenshi", "Alpha Denshi Co."),
    (183, "coleco", "Coleco"),
    (184, "playchoice", "PlayChoice"),
    (185, "atlus", "Atlus"),
    (186, "banpresto", "Banpresto"),
    (187, "semicom", "SemiCom"),
    (188, "universal", "Universal"),
    (189, "mitchell", "Mitchell"),
    (190, "seibukaihatsu", "Seibu Kaihatsu"),
    (191, "toaplan", "Toaplan"),
    (192, "cinematronics", "Cinematronics"),
    (193, "incredibletech", "Incredible Technologies"),
    (194, "gaelco", "Gaelco"),
    (195, "megatech", "Mega-Tech"),
    (196, "megaplay", "Mega-Play"),
    (209, "gottlieb", "Gottlieb"),
];

/// The arcade board of a ScreenScraper system id: `(short name, display
/// name)`.
pub fn get_arcade_system(id: u16) -> Option<(&'static str, &'static str)> {
    ARCADE_SYSTEMS
        .binary_search_by_key(&id, |(i, _, _)| *i)
        .ok()
        .map(|i| (ARCADE_SYSTEMS[i].1, ARCADE_SYSTEMS[i].2))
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
    fn batocera_names() {
        // sorted for the binary search, and none shadows an ES name
        assert!(BATOCERA_NAMES.windows(2).all(|w| w[0].0 < w[1].0));
        for (name, _) in BATOCERA_NAMES {
            assert!(!PLATFORM_NAMES.contains(name), "{name}");
        }
        // aliases of ES's ids, Batocera-only ids after ES's count
        assert_eq!(get_platform_id("megacd"), SegaCd);
        assert_eq!(get_platform_id("jaguar"), AtariJaguar);
        assert_eq!(get_platform_id("xegs"), AtariXe);
        assert_eq!(get_platform_id("thomson"), ThomsonMoto);
        assert_eq!(get_platform_id("imageviewer"), Imageviewer);
        assert!(Imageviewer > PlatformCount);
        assert_eq!(get_platform_id("snes-msu1"), SuperNintendoMsu1);
        // every Batocera-only id has a name that leads back to it
        for (_, id) in BATOCERA_NAMES {
            assert_eq!(get_platform_id(get_platform_name(*id)), *id);
        }
        assert_eq!(get_platform_name(Teknoparrot), "pcarcade");
        assert_eq!(get_platform_name(Vic20), "c20");
        // Windows apart from DOS and from Moonlight (Batocera's alias)
        assert_eq!(get_platform_id("windows"), Windows);
        assert_eq!(get_platform_id("windows3x"), Windows3x);
        assert!(Windows > PlatformCount && Windows3x > PlatformCount);
        assert_eq!(get_platform_name(Windows), "windows");
        assert_eq!(get_platform_name(Windows3x), "windows3x");
        // MiSTerStation's names: sorted, never shadowing ES's or
        // Batocera's, each id's name leading back to it
        assert!(MISTERSTATION_NAMES.windows(2).all(|w| w[0].0 < w[1].0));
        for (name, id) in MISTERSTATION_NAMES {
            assert!(!PLATFORM_NAMES.contains(name), "{name}");
            assert!(BATOCERA_NAMES.iter().all(|(n, _)| n != name), "{name}");
            assert!(*id > PlatformCount, "{name}");
            assert_eq!(get_platform_id(get_platform_name(*id)), *id, "{name}");
        }
        assert_eq!(get_platform_id("x1"), SharpX1);
        assert_eq!(get_platform_id("pc6001"), NecPc6001);
        assert_eq!(get_platform_name(NecPc6001), "pc6001");
        assert_eq!(get_platform_id("3b1"), Att3b1);
        assert_eq!(get_platform_id("xl1200"), SymbolicsXl1200);
        // aliases: the CD-i and the Spectravideo keep their names
        assert_eq!(get_platform_id("cdimono1"), PhilipsCdi);
        assert_eq!(get_platform_name(PhilipsCdi), "cdi");
        assert_eq!(get_platform_id("sv328"), Spectravideo);
        // ES's names keep their ids and their case-sensitivity
        assert_eq!(get_platform_id("bbcmicro"), BbcMicro);
        assert_eq!(get_platform_id("segacd"), SegaCd);
        assert_eq!(get_platform_id("NES"), PlatformUnknown);
        assert_eq!(
            get_platform_id_ignore_case("NES"),
            NintendoEntertainmentSystem
        );
        assert_eq!(get_platform_id_ignore_case("MegaCD"), SegaCd);
        assert_eq!(get_platform_id_ignore_case("bogus"), PlatformUnknown);
    }

    #[test]
    fn arcade_systems() {
        assert_eq!(ARCADE_SYSTEMS.len(), 62);
        assert!(ARCADE_SYSTEMS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(get_arcade_system(6), Some(("cps1", "CPS-1")));
        assert_eq!(get_arcade_system(209), Some(("gottlieb", "Gottlieb")));
        assert_eq!(get_arcade_system(5), None);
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
