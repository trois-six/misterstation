use super::*;

/// A MiSTer.ini like the shipped one: `[MiSTer]` with the VGA scaler on,
/// comments, CRLF line ends, no `[Menu]`.
const INI: &[u8] = b"[MiSTer]\r\n; analog\r\nvga_scaler=1\r\nfb_terminal=1\r\nvideo_mode=8\r\n\r\n[SNES]\r\nvga_scaler=0\r\n";

/// The roots of a fake SD card holding `ini` as MiSTer.ini.
fn card(ini: Option<&[u8]>) -> (tempfile::TempDir, Roots, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let roots = Roots::under(t.path());
    std::fs::create_dir_all(&roots.media_fat).unwrap();
    let path = roots.media_fat.join(ini::INI_NAME);
    if let Some(data) = ini {
        std::fs::write(&path, data).unwrap();
    }
    (t, roots, path)
}

fn menu_values(path: &Path) -> Vec<Option<String>> {
    let file = IniFile::open(path).unwrap();
    KEYS.iter().map(|k| file.doc.get(SECTION, k)).collect()
}

#[test]
fn the_output_follows_main_s_con_crt() {
    let parse = |text: &str| {
        CrtOutput::of_config(&ini::parse(Some(text.as_bytes()), &ParseContext::menu(None)).config)
    };
    assert_eq!(parse(""), CrtOutput::Off);
    assert_eq!(parse("[MiSTer]\nfb_terminal=2\n"), CrtOutput::Khz15);
    assert_eq!(
        parse("[MiSTer]\nfb_terminal=2\nforced_scandoubler=1\n"),
        CrtOutput::Khz31
    );
    assert_eq!(
        parse("[MiSTer]\nfb_terminal=2\nvga_scaler=1\n"),
        CrtOutput::Off
    );
    assert_eq!(
        parse("[MiSTer]\nfb_terminal=2\ndirect_video=1\n"),
        CrtOutput::Off
    );
    // the menu core's own section wins
    assert_eq!(
        parse("[MiSTer]\nvga_scaler=1\n[Menu]\nfb_terminal=2\nvga_scaler=0\n"),
        CrtOutput::Khz15
    );
    // a core's section does not apply to the menu
    assert_eq!(parse("[SNES]\nfb_terminal=2\n"), CrtOutput::Off);
}

#[test]
fn on_writes_the_menu_section_and_off_gives_the_bytes_back() {
    let (_t, roots, path) = card(Some(INI));
    assert_eq!(status(&roots).unwrap(), CrtOutput::Off);

    assert!(set(&roots, CrtOutput::Khz15).unwrap());
    assert_eq!(status(&roots).unwrap(), CrtOutput::Khz15);
    assert_eq!(
        menu_values(&path),
        [Some("2"), Some("0"), Some("0"), Some("0")].map(|v| v.map(str::to_owned))
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.ends_with(
            "[Menu]\r\nfb_terminal=2\r\nvga_scaler=0\r\ndirect_video=0\r\nforced_scandoubler=0\r\n"
        ),
        "{text:?}"
    );
    // the cores' sections untouched, the previous file kept as Main's .bak
    assert!(text.starts_with("[MiSTer]\r\n; analog\r\nvga_scaler=1\r\n"));
    assert_eq!(
        std::fs::read(path.with_file_name("MiSTer.ini.bak")).unwrap(),
        INI
    );
    assert!(roots.media_fat.join(STATE_FILE).is_file());
    assert_eq!(
        std::fs::read(roots.media_fat.join(ORIGINAL_FILE)).unwrap(),
        INI
    );

    // 15 -> 31 kHz: the state of the first change kept
    assert!(set(&roots, CrtOutput::Khz31).unwrap());
    assert_eq!(status(&roots).unwrap(), CrtOutput::Khz31);
    assert_eq!(
        std::fs::read(roots.media_fat.join(ORIGINAL_FILE)).unwrap(),
        INI
    );

    assert!(set(&roots, CrtOutput::Off).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), INI);
    assert_eq!(status(&roots).unwrap(), CrtOutput::Off);
    assert!(!roots.media_fat.join(STATE_FILE).exists());
    assert!(!roots.media_fat.join(ORIGINAL_FILE).exists());
    // nothing more to do
    assert!(!set(&roots, CrtOutput::Off).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), INI);
}

#[test]
fn placeholders_and_values_of_the_menu_section_come_back() {
    let ini = b"[MiSTer]\nfb_terminal=1\n\n[Menu]\n;fb_terminal=1\nvga_scaler=1\nvideo_mode=0\n";
    let (_t, roots, path) = card(Some(ini));
    assert!(set(&roots, CrtOutput::Khz15).unwrap());
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "[MiSTer]\nfb_terminal=1\n\n[Menu]\nfb_terminal=2\nvga_scaler=0\nvideo_mode=0\ndirect_video=0\nforced_scandoubler=0\n"
    );
    assert!(set(&roots, CrtOutput::Off).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), ini);
}

#[test]
fn off_after_another_edit_puts_each_option_back_and_keeps_the_edit() {
    let ini = b"[MiSTer]\nvga_scaler=1\n\n[Menu]\nforced_scandoubler=1\n";
    let (_t, roots, path) = card(Some(ini));
    set(&roots, CrtOutput::Khz15).unwrap();
    // the user changes another option meanwhile
    let mut file = IniFile::open(&path).unwrap();
    file.doc.set(ini::MAIN_SECTION, "video_mode", "8").unwrap();
    file.save().unwrap();

    assert!(set(&roots, CrtOutput::Off).unwrap());
    let file = IniFile::open(&path).unwrap();
    assert_eq!(
        file.doc.get(ini::MAIN_SECTION, "video_mode").as_deref(),
        Some("8")
    );
    assert_eq!(menu_values(&path), [None, None, None, Some("1".to_owned())]);
    assert_eq!(status(&roots).unwrap(), CrtOutput::Off);
    assert!(!roots.media_fat.join(STATE_FILE).exists());
}

#[test]
fn a_later_section_overriding_the_options_is_refused_and_undone() {
    // Main reads sections in file order: the second [MiSTer] block wins
    let ini = b"[Menu]\nvideo_mode=8\n\n[MiSTer]\nvga_scaler=1\n";
    let (_t, roots, path) = card(Some(ini));
    let e = set(&roots, CrtOutput::Khz15).unwrap_err();
    assert!(e.contains("does not read back"), "{e}");
    assert_eq!(std::fs::read(&path).unwrap(), ini);
    assert!(!roots.media_fat.join(STATE_FILE).exists());
}

#[test]
fn a_missing_ini_is_created_from_the_example_and_removed_again() {
    let (_t, roots, path) = card(None);
    let example = b"[MiSTer]\n;fb_terminal=1\n";
    std::fs::write(path.with_file_name(ini::EXAMPLE_INI_NAME), example).unwrap();
    assert!(set(&roots, CrtOutput::Khz15).unwrap());
    assert!(path.is_file());
    assert!(!roots.media_fat.join(ORIGINAL_FILE).exists());
    assert!(set(&roots, CrtOutput::Off).unwrap());
    assert!(!path.exists());
}

#[test]
fn off_without_a_record_restores_main_s_default_terminal() {
    let ini = b"[MiSTer]\nfb_terminal=2\n";
    let (_t, roots, path) = card(Some(ini));
    assert_eq!(status(&roots).unwrap(), CrtOutput::Khz15);
    assert!(set(&roots, CrtOutput::Off).unwrap());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[MiSTer]\nfb_terminal=2\n\n[Menu]\nfb_terminal=1\n"
    );
    assert_eq!(status(&roots).unwrap(), CrtOutput::Off);
}

#[test]
fn a_record_for_another_ini_is_rolled_back_first() {
    let (_t, roots, path) = card(Some(INI));
    set(&roots, CrtOutput::Khz15).unwrap();
    // an alternative INI was selected since (as recorded, another path)
    let other = roots.media_fat.join("MiSTer_alt.ini");
    std::fs::rename(&path, &other).unwrap();
    std::fs::write(&path, INI).unwrap();
    let state = read_state(&roots).unwrap();
    let moved = State {
        ini: other.clone(),
        ..state
    };
    std::fs::write(roots.media_fat.join(STATE_FILE), moved.text()).unwrap();

    assert!(set(&roots, CrtOutput::Khz31).unwrap());
    assert_eq!(std::fs::read(&other).unwrap(), INI);
    assert_eq!(status(&roots).unwrap(), CrtOutput::Khz31);
    assert_eq!(read_state(&roots).unwrap().ini, path);
}

#[test]
fn the_state_reads_back_what_it_wrote() {
    let state = State {
        ini: PathBuf::from("/media/fat/MiSTer.ini"),
        existed: true,
        previous: [None, Some("1".to_owned()), None, Some("0".to_owned())],
    };
    assert_eq!(State::parse(&state.text()), state);
    assert!(state.text().contains("previous.vga_scaler=1\n"));
}
