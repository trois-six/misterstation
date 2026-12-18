use std::io::Read;
use std::os::unix::fs::FileExt;

use super::drive::tests::{MemoryDisc, data_sector};
use super::fuse::Contents;
use super::layout::TrackMode;
use super::*;

fn id(console: u16, serial: Option<&str>, label: Option<&str>, hash: Option<&str>) -> DiscId {
    DiscId {
        console,
        serial: serial.map(str::to_owned),
        label: label.map(str::to_owned),
        hash: hash.map(str::to_owned),
    }
}

fn disc(id: DiscId) -> Disc {
    Disc {
        device: PathBuf::from("/dev/sr0"),
        layout: Layout::new(&[(1, 0, TrackMode::Mode2)], 1000).unwrap(),
        id,
    }
}

#[test]
fn modes_of_the_setting() {
    for mode in [Mode::Off, Mode::Ask, Mode::Auto] {
        assert_eq!(Mode::from_setting(mode.as_setting()), mode);
    }
    assert_eq!(Mode::from_setting(""), Mode::Off);
    assert_eq!(Mode::from_setting("yes"), Mode::Off);
}

#[test]
fn names_of_a_disc() {
    let d = disc(id(
        PLAYSTATION,
        Some("SLUS-00594"),
        Some("FF7"),
        Some("abcdef0123"),
    ));
    assert_eq!(d.console_name(), "PlayStation");
    assert_eq!(d.systems(), ["psx"]);
    assert_eq!(d.stem(), "SLUS-00594");
    assert_eq!(d.default_title(), "PlayStation disc SLUS-00594");

    let d = disc(id(NEO_GEO_CD, None, Some("METAL:SLUG"), Some("abcdef0123")));
    assert_eq!(d.stem(), "METAL_SLUG abcdef01");
    assert_eq!(d.default_title(), "Neo Geo CD disc METAL:SLUG");

    let d = disc(id(CDI, None, None, None));
    let short = format!("{:08x}", d.layout.fingerprint() % (1 << 32));
    assert_eq!(d.stem(), format!("CD-i {short}"));
    assert_eq!(d.default_title(), format!("CD-i disc {short}"));
    assert_eq!(d.systems(), ["cdimono1", "cdi"]);

    let d = disc(id(9999, None, None, None));
    assert_eq!(d.console_name(), "CD");
    assert!(d.systems().is_empty());
}

/// A PlayStation disc in memory (an ISO 9660 volume with `SYSTEM.CNF`)
/// and an audio track.
fn playstation() -> (MemoryDisc, Layout) {
    let mut sectors = vec![[0u8; RAW_SECTOR]; 450];
    let mut pvd = vec![0u8; 2048];
    pvd[0] = 1;
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[8..19].copy_from_slice(b"PLAYSTATION");
    pvd[128..130].copy_from_slice(&2048u16.to_le_bytes());
    pvd[156] = 34;
    pvd[158..162].copy_from_slice(&18u32.to_le_bytes());
    pvd[166..170].copy_from_slice(&2048u32.to_le_bytes());
    // the root directory (sector 18): SYSTEM.CNF at 19, the boot file at 20
    let record = |name: &[u8], sector: u32, size: u32, dir: bool| {
        let len = (33 + name.len() + 1) & !1;
        let mut r = vec![0u8; len];
        r[0] = u8::try_from(len).unwrap();
        r[2..6].copy_from_slice(&sector.to_le_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[25] = if dir { 2 } else { 0 };
        r[32] = u8::try_from(name.len()).unwrap();
        r[33..33 + name.len()].copy_from_slice(name);
        r
    };
    let cnf = b"BOOT = cdrom:\\SCUS_944.55;1\r\n";
    let mut root = Vec::new();
    root.extend(record(&[0], 18, 2048, true));
    root.extend(record(&[1], 18, 2048, true));
    root.extend(record(
        b"SYSTEM.CNF;1",
        19,
        u32::try_from(cnf.len()).unwrap(),
        false,
    ));
    root.extend(record(b"SCUS_944.55;1", 20, 2048, false));
    for (lba, data) in [
        (16u32, &pvd[..]),
        (18, &root[..]),
        (19, &cnf[..]),
        (20, b"PS-X EXE"),
    ] {
        sectors[lba as usize] = data_sector(lba, 2, data);
    }
    sectors[0] = data_sector(0, 2, b"");
    let mut terminator = [0u8; 2048];
    terminator[0] = 255;
    sectors[17] = data_sector(17, 2, &terminator);
    // an audio sector of track 2
    sectors[300] = [7; RAW_SECTOR];
    let layout = Layout::new(&[(1, 0, TrackMode::Mode2), (2, 400, TrackMode::Audio)], 450).unwrap();
    let disc = MemoryDisc {
        sectors,
        reads: 0,
        bad: vec![],
    };
    (disc, layout)
}

#[test]
fn a_playstation_disc_is_identified() {
    let (mut memory, layout) = playstation();
    let probe = identify(Path::new("/dev/sr0"), &mut memory, layout.clone());
    let Probe::Disc(d) = &probe else {
        panic!("{probe:?}");
    };
    assert_eq!(d.id.console, PLAYSTATION);
    assert_eq!(d.id.serial.as_deref(), Some("SCUS-94455"));
    assert!(d.id.hash.is_some());
    assert_eq!(d.stem(), "SCUS-94455");
    assert_eq!(probe.fingerprint(), Some(layout.fingerprint()));

    // a disc no core plays
    let mut blank = MemoryDisc {
        sectors: vec![[0u8; RAW_SECTOR]; 450],
        reads: 0,
        bad: vec![],
    };
    let probe = identify(Path::new("/dev/sr0"), &mut blank, layout.clone());
    assert_eq!(probe, Probe::Unknown(layout.fingerprint()));
    assert_eq!(Probe::NoDisc.fingerprint(), None);
}

#[test]
fn probing_what_is_not_a_drive() {
    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(probe(file.path()).is_err());
    assert!(probe(Path::new("/nonexistent/sr9")).is_err());
    // (the machine's drives, if any: listed without opening them)
    let _ = devices();
}

/// The served files, read without the kernel.
#[test]
fn served_files_map_to_the_disc_sectors() {
    let (memory, layout) = playstation();
    let cue = layout.cue_sheet("G").into_bytes();
    let files = DiscFiles {
        cache: Arc::new(SectorCache::new(Box::new(memory), layout.clone())),
        cue_ino: 3,
        cue: cue.clone(),
        files: vec![(4, 0), (5, layout.tracks[1].file_start)],
    };
    let mut out = vec![0u8; 100];
    assert_eq!(files.read(3, 0, &mut out), Ok(100.min(cue.len())));
    assert_eq!(&out[..10], &cue[..10]);
    assert_eq!(files.read(3, cue.len() as u64, &mut out), Ok(0));
    // across two sectors of track 1: sector 16's end, sector 17's start
    let mut out = vec![0u8; 40];
    assert_eq!(files.read(4, 17 * SECTOR_BYTES - 20, &mut out), Ok(40));
    let s16 = data_sector(16, 2, b"");
    assert_eq!(&out[..12], &s16[RAW_SECTOR - 20..RAW_SECTOR - 8]);
    assert_eq!(&out[20..32], &s16[..12]);
    // track 2's file starts with silence (sector 250)
    let mut out = vec![1u8; 16];
    assert_eq!(files.read(5, 0, &mut out), Ok(16));
    assert_eq!(out, [0u8; 16]);
    assert_eq!(files.read(9, 0, &mut out), Err(libc::ENOENT));
    assert_eq!(files.read(5, 300 * SECTOR_BYTES, &mut out), Err(libc::EIO));
}

/// Runs [`served_inside_a_namespace`] in a user and mount namespace of
/// its own (`unshare -rm`), where mounting FUSE needs no privilege.
#[test]
fn a_disc_is_served_through_the_kernel() {
    let exe = std::env::current_exe().unwrap();
    let output = std::process::Command::new("unshare")
        .args(["-rm", "--"])
        .arg(exe)
        .args([
            "--exact",
            "app::mister::system::disc::tests::served_inside_a_namespace",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .output();
    let output = match output {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("SKIPPED a_disc_is_served_through_the_kernel: no unshare (util-linux)");
            return;
        }
        r => r.unwrap(),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("1 passed"),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "run in a namespace of its own by a_disc_is_served_through_the_kernel"]
fn served_inside_a_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let mount = dir.path().join("disc");
    let (memory, layout) = playstation();
    let sectors = memory.sectors.clone();
    let served = serve_reader(Box::new(memory), layout.clone(), "SCUS-94455", &mount).unwrap();
    assert_eq!(served.cue_path(), mount.join("SCUS-94455/SCUS-94455.cue"));
    assert_eq!(
        fs::read_to_string(served.cue_path()).unwrap(),
        layout.cue_sheet("SCUS-94455")
    );
    let folder = mount.join("SCUS-94455");
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "SCUS-94455 (Track 1).bin",
            "SCUS-94455 (Track 2).bin",
            "SCUS-94455.cue"
        ]
    );
    let track1 = fs::read(folder.join("SCUS-94455 (Track 1).bin")).unwrap();
    assert_eq!(track1.len(), 250 * RAW_SECTOR);
    let expected: Vec<u8> = sectors[..250].iter().flatten().copied().collect();
    assert_eq!(md5::compute(&track1), md5::compute(&expected));
    let file = fs::File::open(folder.join("SCUS-94455 (Track 2).bin")).unwrap();
    assert_eq!(file.metadata().unwrap().len(), 200 * RAW_SECTOR as u64);
    let mut sector = [0u8; RAW_SECTOR];
    file.read_exact_at(&mut sector, 50 * SECTOR_BYTES).unwrap();
    assert_eq!(sector, sectors[300]);
    let mut all = Vec::new();
    (&file).read_to_end(&mut all).unwrap();
    assert_eq!(all.len(), 200 * RAW_SECTOR);
    // read-only, and nothing else there
    assert!(fs::write(folder.join("x"), b"x").is_err());
    assert!(
        fs::OpenOptions::new()
            .write(true)
            .open(folder.join("SCUS-94455.cue"))
            .is_err()
    );
    assert_eq!(
        fs::metadata(folder.join("cd_bios.rom")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    drop(file);
    drop(served);
    assert!(!mount.exists());
}
