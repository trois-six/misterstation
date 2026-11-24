use super::*;

fn device(vendor: u16, product: u16, name: &str, abs_xy: bool) -> InputDevice {
    InputDevice {
        vendor,
        product,
        name: name.to_owned(),
        uniq: String::new(),
        abs_xy,
    }
}

fn no_setting(_: &str) -> String {
    String::new()
}

/// The kind of gun `device` is, and whether Main_MiSTer knows it.
fn kind(device: &InputDevice) -> Option<(GunKind, Option<MainQuirk>)> {
    find(device, no_setting).map(|m| (m.family.kind, m.main_quirk()))
}

#[test]
fn the_uevent_of_an_input_device_is_parsed() {
    let uevent = "PRODUCT=3/16c0/f38/111\n\
                  NAME=\"Unknown SindenLightgun Mouse\"\n\
                  PHYS=\"usb-ff540000.usb-1.2/input2\"\n\
                  UNIQ=\"\"\n\
                  PROP=0\n\
                  EV=1f\n\
                  KEY=1f0000 0 0 0 0\n\
                  ABS=100 3\n\
                  MODALIAS=input:b0003v16C0p0F38e0111-e0,1,2,3,4,k110\n";
    assert_eq!(
        InputDevice::parse(uevent),
        InputDevice {
            vendor: 0x16c0,
            product: 0x0f38,
            name: "Unknown SindenLightgun Mouse".to_owned(),
            uniq: String::new(),
            abs_xy: true,
        }
    );
    // a keyboard node: no ABS line; a joystick with one absolute axis
    let keyboard = InputDevice::parse("PRODUCT=3/2341/8042/1\nNAME=\"x\"\nUNIQ=\"HIDAF\"\n");
    assert_eq!((keyboard.vendor, keyboard.product), (0x2341, 0x8042));
    assert_eq!(keyboard.uniq, "HIDAF");
    assert!(!keyboard.abs_xy);
    assert!(!InputDevice::parse("ABS=1\n").abs_xy);
    assert_eq!(InputDevice::parse(""), InputDevice::default());
}

#[test]
fn globs_as_udev_matches_them() {
    assert!(glob_match(
        "Unknown SindenLightgun*",
        "Unknown SindenLightgun"
    ));
    assert!(glob_match(
        "Unknown SindenLightgun*",
        "Unknown SindenLightgun Mouse"
    ));
    assert!(!glob_match("Unknown SindenLightgun*", "Unknown Sinden"));
    assert!(glob_match(
        "OpenFIRE FIRECon P[1-4] *",
        "OpenFIRE FIRECon P2 Mouse"
    ));
    assert!(!glob_match(
        "OpenFIRE FIRECon P[1-4] *",
        "OpenFIRE FIRECon P2"
    ));
    assert!(!glob_match(
        "OpenFIRE FIRECon P[1-4] *",
        "OpenFIRE FIRECon P5 Mouse"
    ));
    assert!(glob_match("OpenFIRE FIRECon P[1-4]", "OpenFIRE FIRECon P4"));
    assert!(glob_match("Ultimarc Ultimarc", "Ultimarc Ultimarc"));
    assert!(!glob_match("Ultimarc Ultimarc", "Ultimarc Ultimarc2"));
    assert!(glob_match("a*b*c", "aXbYbZc"));
    assert!(!glob_match("a*b*c", "aXbYbZ"));
    assert!(glob_match("*", ""));
}

#[test]
fn every_family_by_its_ids() {
    use GunKind::*;
    use MainQuirk::*;
    let cases = [
        // Main_MiSTer's ids (input.cpp)
        ((0x16c0, 0x0f01), Sinden, Lightgun),
        ((0x16d0, 0x0f39), Sinden, Lightgun),
        ((0x0b9a, 0x016a), GunCon2, LightgunCrt),
        ((0x0b9a, 0x0800), GunCon3, Lightgun),
        ((0x1209, 0x0001), XGunner, LightgunMouse),
        ((0x1209, 0x0004), XGunner, LightgunMouse),
        ((0x2341, 0x8042), Gun4Ir, Lightgun),
        ((0x2341, 0x8049), Gun4Ir, Lightgun),
        ((0x3673, 0x0100), Blamcon, Lightgun),
        ((0x3673, 0x0203), Blamcon, Lightgun),
        ((0x0483, 0x5750), RetroShooter, LightgunMouse),
        ((0x0483, 0x5753), RetroShooter, LightgunMouse),
    ];
    for ((vendor, product), family, quirk) in cases {
        assert_eq!(
            kind(&device(vendor, product, "", true)),
            Some((family, Some(quirk))),
            "{vendor:04x}:{product:04x}"
        );
    }
    // next to them: not guns
    for (vendor, product) in [
        (0x16c0, 0x0f03),
        (0x16c0, 0x0487),
        (0x0b9a, 0x016b),
        (0x1209, 0x0005),
        (0x2341, 0x8041),
        (0x2341, 0x804a),
        (0x3673, 0x0104),
        (0x0483, 0x5754),
        (0x045e, 0x028e),
    ] {
        assert_eq!(kind(&device(vendor, product, "", true)), None);
    }
    // the AimTrak: Main's `lightgun` flag without a quirk
    assert_eq!(
        kind(&device(0xd209, 0x1601, "", true)),
        Some((AimTrak, None))
    );
}

#[test]
fn tagged_ids_need_their_tag() {
    // OpenFIRE: its vendor id and the name prefix
    let mut openfire = device(0xf143, 0x1998, "OpenFIRE FIRECon P1", true);
    assert_eq!(
        kind(&openfire),
        Some((GunKind::OpenFire, Some(MainQuirk::Lightgun)))
    );
    openfire.name = "Something".to_owned();
    assert_eq!(kind(&openfire), None);
    // a GunCon through an adapter: the tag in UNIQ or in the name
    let mut zord = device(0x2341, 0x8036, "Arduino LLC Arduino Leonardo", true);
    zord.uniq = "RZordPsGun1".to_owned();
    assert_eq!(
        kind(&zord),
        Some((GunKind::GunConAdapter, Some(MainQuirk::Lightgun)))
    );
    let zord = device(0x1209, 0x595a, "RZordPsGun", true);
    assert_eq!(kind(&zord).unwrap().0, GunKind::GunConAdapter);
    let reflex = device(0x16d0, 0x127e, "ReflexPSGun", true);
    assert_eq!(kind(&reflex).unwrap().0, GunKind::GunConAdapter);
    // the adapters in another mode are pads
    assert_eq!(kind(&device(0x16d0, 0x127e, "ReflexPSPad", true)), None);
    assert_eq!(kind(&device(0x1209, 0x595a, "RZordPsPad", true)), None);
}

#[test]
fn every_family_by_batocera_s_names() {
    use GunKind::*;
    let cases = [
        ("Unknown SindenLightgun Mouse", Sinden),
        ("HONGWEIHUA XGUNNER-P1 Mouse", XGunner),
        ("Arduino LLC GUN4IR Pro Micro P1 Mouse", Gun4Ir),
        ("Arduino LLC GUN4IR Micro P2", Gun4Ir),
        ("Arduino LLC GUN4IR P3 Keyboard", Gun4Ir),
        ("OpenFIRE FIRECon P1 Mouse", OpenFire),
        ("Props3D Blamcon Lightgun - P2 Mouse", Blamcon),
        ("3AGAME 3A-3H Retro Shooter 1 Mouse", RetroShooter),
        ("Aimtrak ATRAK Device #1", AimTrak),
        ("Ultimarc Ultimarc", AimTrak),
        ("Ultimarc ATRAK Device #8 Mouse", AimTrak),
        ("Arduino LLC Arduino Micro Mouse", AeLightgun),
        ("HJZ Mayflash Wiimote PC Adapter Mouse", DolphinBar),
        ("Fusion Mini P2 Mouse", Fusion),
        ("Fusion Piggie 3 Keyboard", Fusion),
        ("OneHit OneHit #1", OneHit),
        ("Adafruit ItsyBitsy 32u4 3V 8MHz", Samco),
    ];
    for (name, family) in cases {
        // ids that are no gun's: the name alone, and no Main quirk
        let found = find(&device(0x1234, 0x5678, name, true), no_setting).unwrap();
        assert_eq!(found.family.kind, family, "{name}");
        assert_eq!(found.main_quirk(), None, "{name}");
        assert!(found.aims, "{name}");
    }
    for name in [
        "Sinden",
        "Fusion Mini P3",
        "HJZ Mayflash Wiimote PC Adapter Keyboard",
        // Batocera's virtual guns are udev's, not the table's
        "Sinden lightgun",
        "Gun4ir",
        // the Wiimote and the Steam Deck need Batocera's daemons
        "Nintendo Wii Remote IR",
        "Steam Deck",
    ] {
        assert_eq!(kind(&device(0x1234, 0x5678, name, true)), None, "{name}");
    }
}

#[test]
fn the_gamepad_nodes_batocera_disables_never_aim() {
    for (vendor, product, gamepad) in [
        (0xf143, 0x1998, "OpenFIRE FIRECon P1"),
        (0x1209, 0x0002, "HONGWEIHUA XGUNNER-P2"),
        (0x0483, 0x5751, "3AGAME 3A-3H Retro Shooter 2"),
        (0x1234, 0x5678, "Fusion Piggie 4"),
    ] {
        let found = find(&device(vendor, product, gamepad, true), no_setting).unwrap();
        assert!(!found.aims, "{gamepad}");
        let mouse = format!("{gamepad} Mouse");
        assert!(
            find(&device(vendor, product, &mouse, true), no_setting)
                .unwrap()
                .aims
        );
    }
    // nor a node without absolute axes (a keyboard node)
    let keyboard = device(0x16c0, 0x0f38, "Unknown SindenLightgun Keyboard", false);
    assert!(!find(&keyboard, no_setting).unwrap().aims);
}

#[test]
fn a_leonardo_is_a_samco_gun_in_gun_mode_only() {
    let leonardo = device(0x2341, 0x8036, "Arduino LLC Arduino Leonardo", true);
    assert_eq!(find(&leonardo, no_setting), None);
    let mode = |value: &'static str| {
        move |key: &str| {
            assert_eq!(key, "controllers.samco-guns.mode");
            value.to_owned()
        }
    };
    assert_eq!(find(&leonardo, mode("mouse")), None);
    assert_eq!(
        find(&leonardo, mode("gun")).map(|m| m.family.kind),
        Some(GunKind::Samco)
    );
}

#[test]
fn only_the_sinden_needs_the_border() {
    for family in FAMILIES {
        assert_eq!(family.need_borders, family.kind == GunKind::Sinden);
        // every family is found some way, and a quirk needs Main's ids
        assert!(!family.ids.is_empty() || !family.names.is_empty());
        assert!(family.main.is_none() || !family.ids.is_empty());
    }
    // one row per kind
    for (i, a) in FAMILIES.iter().enumerate() {
        assert!(FAMILIES[i + 1..].iter().all(|b| b.kind != a.kind));
    }
}
