use super::*;
use std::sync::Mutex;

const RELEASE: &str = "6.18.38-MiSTer";
const VERSION: &str = "Linux version 6.18.38-MiSTer (test) #1 SMP Sat Sep 12 20:19:51 CST 2026";
const VERMAGIC: &str = "6.18.38-MiSTer SMP mod_unload ARMv7 p2v8 ";

fn running() -> RunningKernel {
    RunningKernel {
        release: RELEASE.to_owned(),
        proc_version: VERSION.to_owned(),
    }
}

/// A module image: `fill` bytes of `byte` (its first byte tells the fake
/// system which module it is), then a `.modinfo` with `vermagic`.
fn image(byte: u8, fill: usize, vermagic: &str) -> Vec<u8> {
    let mut v = vec![byte; fill];
    v.extend_from_slice(b"\0license=GPL\0vermagic=");
    v.extend_from_slice(vermagic.as_bytes());
    v.extend_from_slice(b"\0name=x\0");
    v
}

/// The modules of the fixture, in load order.
fn module_files() -> Vec<(&'static str, Vec<u8>)> {
    ["mc.ko", "videodev.ko", "videobuf2-common.ko", "uvcvideo.ko"]
        .iter()
        .enumerate()
        .map(|(i, f)| (*f, image(u8::try_from(i).unwrap() + 1, 100 + i, VERMAGIC)))
        .collect()
}

fn sha_hex(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// A manifest as package.py writes it.
fn manifest_text(release: &str, version: &str, modules: &[(&str, Vec<u8>)]) -> String {
    let list: Vec<String> = modules
        .iter()
        .map(|(f, b)| {
            format!(
                "  {{\n   \"file\": \"{f}\",\n   \"size\": {},\n   \"sha256\": \"{}\"\n  }}",
                b.len(),
                sha_hex(b)
            )
        })
        .collect();
    format!(
        "{{\n \"format\": 1,\n \"id\": \"{}\",\n \"kernel_release\": \"{release}\",\n \"proc_version\": \"{version}\",\n \"vermagic\": \"{VERMAGIC}\",\n \"zimage_sha256\": \"00\",\n \"linux_release\": \"260912\",\n \"source_commit\": \"6a581bac4\",\n \"source\": \"https://github.com/MiSTer-devel/Linux-Kernel_MiSTer\",\n \"recipe\": \"abc\",\n \"modules\": [\n{}\n ]\n}}\n",
        kernel_id(version),
        list.join(",\n")
    )
}

/// Installs a kernel's folder as Downloader would, under `media_fat`.
fn install(media_fat: &Path, manifest: &str, modules: &[(&str, Vec<u8>)]) -> PathBuf {
    let dir = modules_dir(media_fat, &running());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), manifest).unwrap();
    for (f, b) in modules {
        std::fs::write(dir.join(f), b).unwrap();
    }
    // the modes a umask of 022 gives, whatever the tests' umask (with 002
    // every folder is group-writable, and the mode checks would not apply)
    let mode = |path: &Path, mode: u32| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for folder in dir.ancestors().take(4) {
        mode(folder, 0o755);
    }
    mode(&dir.join("manifest.json"), 0o644);
    for (f, _) in modules {
        mode(&dir.join(f), 0o644);
    }
    dir
}

fn install_good(media_fat: &Path) -> PathBuf {
    let modules = module_files();
    install(
        media_fat,
        &manifest_text(RELEASE, VERSION, &modules),
        &modules,
    )
}

/// The system: records loads (by the image's first byte, the module's
/// index + 1) and unloads; fails as told.
#[derive(Default)]
struct FakeSystem {
    uvc: bool,
    loaded: Mutex<Vec<u8>>,
    unloaded: Mutex<Vec<String>>,
    /// Image first bytes `load` refuses with this errno.
    refuse: Vec<(u8, i32)>,
    /// Names `unload` refuses (in use).
    busy: Vec<&'static str>,
}

impl System for FakeSystem {
    fn running_kernel(&self) -> io::Result<RunningKernel> {
        Ok(running())
    }

    fn has_uvc(&self) -> bool {
        self.uvc
    }

    fn load(&self, image: &[u8]) -> io::Result<()> {
        if let Some((_, errno)) = self.refuse.iter().find(|(b, _)| *b == image[0]) {
            return Err(io::Error::from_raw_os_error(*errno));
        }
        self.loaded.lock().unwrap().push(image[0]);
        Ok(())
    }

    fn unload(&self, name: &str) -> io::Result<()> {
        if self.busy.contains(&name) {
            return Err(io::Error::from_raw_os_error(libc::EWOULDBLOCK));
        }
        self.unloaded.lock().unwrap().push(name.to_owned());
        Ok(())
    }
}

fn all_ours() -> Vec<String> {
    ["mc", "videodev", "videobuf2_common", "uvcvideo"]
        .map(String::from)
        .to_vec()
}

#[test]
fn kernel_id_is_the_hash_of_proc_version() {
    // python3: hashlib.sha256(VERSION.encode()).hexdigest()[:16]
    assert_eq!(kernel_id(VERSION), "66a0fdb9f6b17060");
    // The stock 6.18.38-MiSTer of linux_release_20260912 (its
    // /proc/version without the newline).
    assert_eq!(
        kernel_id(
            "Linux version 6.18.38-MiSTer (saar@Gryphon) (arm-none-linux-gnueabihf-gcc (GNU Toolchain for the A-profile Architecture 10.2-2020.11 (arm-10.16)) 10.2.1 20201103, GNU ld (GNU Toolchain for the A-profile Architecture 10.2-2020.11 (arm-10.16)) 2.35.1.20201028) #2 SMP Sat Sep 12 20:19:51 CST 2026"
        ),
        "3a53fb98bca8210a"
    );
    assert_eq!(
        modules_dir(Path::new("/media/fat"), &running()),
        Path::new("/media/fat/linux_modules/6.18.38-MiSTer/66a0fdb9f6b17060")
    );
}

#[test]
fn manifest_is_parsed_in_load_order() {
    let modules = module_files();
    let m = parse_manifest(manifest_text(RELEASE, VERSION, &modules).as_bytes()).unwrap();
    assert_eq!(m.id, kernel_id(VERSION));
    assert_eq!(m.kernel_release, RELEASE);
    assert_eq!(m.proc_version, VERSION);
    assert_eq!(m.vermagic, VERMAGIC);
    let files: Vec<&str> = m.modules.iter().map(|e| e.file.as_str()).collect();
    assert_eq!(
        files,
        ["mc.ko", "videodev.ko", "videobuf2-common.ko", "uvcvideo.ko"]
    );
    assert_eq!(m.modules[2].name(), "videobuf2_common");
    assert_eq!(m.modules[1].size, modules[1].1.len() as u64);
    assert_eq!(hex(&m.modules[0].sha256), sha_hex(&modules[0].1));
}

#[test]
fn bad_manifests_are_refused() {
    let modules = module_files();
    let good = manifest_text(RELEASE, VERSION, &modules);
    let size0 = format!("\"size\": {}", modules[0].1.len());
    let sha = sha_hex(b"x");
    let cases: Vec<String> = vec![
        good.replace("\"format\": 1", "\"format\": 2"),
        good.replace("\"format\": 1,", ""),
        good.replace(
            "\"kernel_release\": \"6.18.38-MiSTer\"",
            "\"kernel_release\": \"\"",
        ),
        good.replace("\"vermagic\"", "\"vermagic_\""),
        good.replace("\"id\"", "\"id_\""),
        good.replace("mc.ko", "../mc.ko"),
        good.replace("mc.ko", "a/mc.ko"),
        good.replace("mc.ko", "mc.so"),
        good.replace("mc.ko", ".ko"),
        good.replace(&size0, "\"size\": 0"),
        good.replace(&size0, "\"size\": -1"),
        good.replace(&size0, "\"size\": 99999999"),
        good.replace(&sha_hex(&modules[0].1), &sha[..62]),
        good.replace(&sha_hex(&modules[0].1), &format!("{}zz", &sha[..62])),
        // the same module twice ("-" and "_" are the same name)
        good.replace("videodev.ko", "videobuf2_common.ko"),
        manifest_text(RELEASE, VERSION, &[]),
        "not json".to_owned(),
    ];
    for case in cases {
        assert!(
            matches!(parse_manifest(case.as_bytes()), Err(Error::BadManifest(_))),
            "{case}"
        );
    }
}

#[test]
fn only_the_exact_kernel_matches() {
    let m = parse_manifest(manifest_text(RELEASE, VERSION, &module_files()).as_bytes()).unwrap();
    assert!(check_kernel(&m, &running()).is_ok());
    let mut other = running();
    other.release = "6.18.39-MiSTer".to_owned();
    assert!(matches!(
        check_kernel(&m, &other),
        Err(Error::OtherKernel { .. })
    ));
    // the same release built again: another time stamp
    let mut rebuilt = running();
    rebuilt.proc_version = VERSION.replace("20:19:51", "21:00:00");
    assert!(check_kernel(&m, &rebuilt).is_err());
    // an id that is not the hash of proc_version
    let mut wrong_id = m.clone();
    wrong_id.id = "0000000000000000".to_owned();
    assert!(check_kernel(&wrong_id, &running()).is_err());
    // a vermagic for another release
    let mut wrong_magic = m.clone();
    wrong_magic.vermagic = "6.18.38-MiSTerX SMP mod_unload ARMv7 p2v8 ".to_owned();
    assert!(check_kernel(&wrong_magic, &running()).is_err());
}

#[test]
fn the_vermagic_is_read_from_modinfo() {
    assert_eq!(modinfo_vermagic(&image(1, 10, VERMAGIC)), Some(VERMAGIC));
    assert_eq!(modinfo_vermagic(&[1, 2, 3]), None);
    // a "vermagic=" inside another string is not one
    assert_eq!(modinfo_vermagic(b"\0xvermagic=a\0"), None);
    // at the very start, and twice the same
    assert_eq!(modinfo_vermagic(b"vermagic=a\0\0vermagic=a\0"), Some("a"));
    // two different ones
    assert_eq!(modinfo_vermagic(b"\0vermagic=a\0vermagic=b\0"), None);
}

#[test]
fn modules_are_checked_by_size_hash_and_vermagic() {
    let modules = module_files();
    let m = parse_manifest(manifest_text(RELEASE, VERSION, &modules).as_bytes()).unwrap();
    assert!(verify_module(&m.modules[0], &modules[0].1, VERMAGIC).is_ok());
    let mut changed = modules[0].1.clone();
    changed[5] ^= 0x80;
    assert!(matches!(
        verify_module(&m.modules[0], &changed, VERMAGIC),
        Err(Error::BadModule { .. })
    ));
    assert!(verify_module(&m.modules[0], &modules[0].1[..99], VERMAGIC).is_err());
    // listed with its hash, but built for another kernel
    let other = [(
        "mc.ko",
        image(1, 100, "6.18.39-MiSTer SMP mod_unload ARMv7 p2v8 "),
    )];
    let m = parse_manifest(manifest_text(RELEASE, VERSION, &other).as_bytes()).unwrap();
    assert!(matches!(
        verify_module(&m.modules[0], &other[0].1, VERMAGIC),
        Err(Error::Vermagic { .. })
    ));
}

#[test]
fn a_kernel_with_uvc_needs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let system = FakeSystem {
        uvc: true,
        ..FakeSystem::default()
    };
    assert_eq!(ensure_loaded(&system, dir.path()).unwrap(), Loaded::Builtin);
}

#[test]
fn missing_modules_say_whether_the_database_is_installed() {
    let dir = tempfile::tempdir().unwrap();
    let system = FakeSystem::default();
    assert!(matches!(
        ensure_loaded(&system, dir.path()),
        Err(Error::NotInstalled)
    ));
    // the database is installed, with an older kernel only
    let old = dir
        .path()
        .join("linux_modules/6.18.30-MiSTer/0123456789abcdef");
    std::fs::create_dir_all(&old).unwrap();
    match ensure_loaded(&system, dir.path()) {
        Err(Error::NoModules { release }) => assert_eq!(release, RELEASE),
        r => panic!("{r:?}"),
    }
    assert!(system.loaded.lock().unwrap().is_empty());
}

#[test]
fn installed_modules_are_loaded_in_order() {
    let dir = tempfile::tempdir().unwrap();
    install_good(dir.path());
    let system = FakeSystem::default();
    assert_eq!(
        ensure_loaded(&system, dir.path()).unwrap(),
        Loaded::Modules { ours: all_ours() }
    );
    assert_eq!(*system.loaded.lock().unwrap(), [1, 2, 3, 4]);
}

#[test]
fn a_folder_for_another_kernel_loads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let modules = module_files();
    let other = VERSION.replace("#1", "#2");
    install(
        dir.path(),
        &manifest_text(RELEASE, &other, &modules),
        &modules,
    );
    let system = FakeSystem::default();
    assert!(matches!(
        ensure_loaded(&system, dir.path()),
        Err(Error::OtherKernel { .. })
    ));
    assert!(system.loaded.lock().unwrap().is_empty());
}

#[test]
fn a_damaged_or_missing_module_loads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let kdir = install_good(dir.path());
    let mut damaged = module_files()[3].1.clone();
    damaged[0] ^= 1;
    std::fs::write(kdir.join("uvcvideo.ko"), &damaged).unwrap();
    let system = FakeSystem::default();
    assert!(matches!(
        ensure_loaded(&system, dir.path()),
        Err(Error::BadModule { .. })
    ));
    std::fs::remove_file(kdir.join("uvcvideo.ko")).unwrap();
    assert!(matches!(
        ensure_loaded(&system, dir.path()),
        Err(Error::Io(_))
    ));
    // a module larger than listed is not read past its size
    let mut longer = module_files()[3].1.clone();
    longer.push(0);
    std::fs::write(kdir.join("uvcvideo.ko"), &longer).unwrap();
    assert!(ensure_loaded(&system, dir.path()).is_err());
    assert!(system.loaded.lock().unwrap().is_empty());
}

#[test]
fn a_refused_module_unloads_the_ones_loaded_before_it() {
    let dir = tempfile::tempdir().unwrap();
    install_good(dir.path());
    let system = FakeSystem {
        refuse: vec![(3, libc::ENOEXEC)],
        ..FakeSystem::default()
    };
    match ensure_loaded(&system, dir.path()) {
        Err(Error::Load { file, .. }) => assert_eq!(file, "videobuf2-common.ko"),
        r => panic!("{r:?}"),
    }
    assert_eq!(*system.loaded.lock().unwrap(), [1, 2]);
    assert_eq!(*system.unloaded.lock().unwrap(), ["videodev", "mc"]);
}

#[test]
fn modules_already_loaded_are_not_ours() {
    let dir = tempfile::tempdir().unwrap();
    install_good(dir.path());
    let system = FakeSystem {
        refuse: vec![(1, libc::EEXIST)],
        ..FakeSystem::default()
    };
    assert_eq!(
        ensure_loaded(&system, dir.path()).unwrap(),
        Loaded::Modules {
            ours: all_ours()[1..].to_vec()
        }
    );
}

#[test]
fn unloading_goes_backwards_and_stops_at_a_module_in_use() {
    let system = FakeSystem::default();
    assert!(unload(&system, &all_ours()).is_empty());
    assert_eq!(
        *system.unloaded.lock().unwrap(),
        ["uvcvideo", "videobuf2_common", "videodev", "mc"]
    );

    let system = FakeSystem {
        busy: vec!["videodev"],
        ..FakeSystem::default()
    };
    assert_eq!(unload(&system, &all_ours()), ["mc", "videodev"]);
    assert_eq!(
        *system.unloaded.lock().unwrap(),
        ["uvcvideo", "videobuf2_common"]
    );
}

#[test]
fn sinden_uevents_are_recognized() {
    let event = |fields: &[&str]| fields.join("\0").into_bytes();
    let add = event(&[
        "add@/devices/platform/soc/ffb40000.usb/usb1/1-1/1-1.2",
        "ACTION=add",
        "DEVPATH=/devices/platform/soc/ffb40000.usb/usb1/1-1/1-1.2",
        "SUBSYSTEM=usb",
        "DEVTYPE=usb_device",
        "PRODUCT=16d0/1097/100",
        "TYPE=239/2/1",
    ]);
    assert_eq!(sinden_uevent(&add), Some(SindenEvent::Added));
    let remove = event(&[
        "ACTION=remove",
        "SUBSYSTEM=usb",
        "DEVTYPE=usb_device",
        "PRODUCT=16d0/1098/1",
    ]);
    assert_eq!(sinden_uevent(&remove), Some(SindenEvent::Removed));
    // its interfaces, other devices, other actions
    for fields in [
        &[
            "ACTION=add",
            "SUBSYSTEM=usb",
            "DEVTYPE=usb_interface",
            "PRODUCT=16d0/1097/100",
        ][..],
        &[
            "ACTION=add",
            "SUBSYSTEM=usb",
            "DEVTYPE=usb_device",
            "PRODUCT=16d0/127e/100",
        ],
        &[
            "ACTION=add",
            "SUBSYSTEM=usb",
            "DEVTYPE=usb_device",
            "PRODUCT=46d/1097/100",
        ],
        &[
            "ACTION=bind",
            "SUBSYSTEM=usb",
            "DEVTYPE=usb_device",
            "PRODUCT=16d0/1097/100",
        ],
        &["ACTION=add", "SUBSYSTEM=block", "DEVTYPE=disk"],
    ] {
        assert_eq!(sinden_uevent(&event(fields)), None, "{fields:?}");
    }
}

#[test]
fn plugged_sindens_are_counted_from_sysfs() {
    let dir = tempfile::tempdir().unwrap();
    let devices = dir.path().join("bus/usb/devices");
    let device = |name: &str, vendor: &str, product: &str| {
        let d = devices.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("idVendor"), format!("{vendor}\n")).unwrap();
        std::fs::write(d.join("idProduct"), format!("{product}\n")).unwrap();
    };
    assert_eq!(count_sindens(dir.path()), 0);
    device("usb1", "1d6b", "0002");
    device("1-1.1", "16d0", "1097");
    assert_eq!(count_sindens(dir.path()), 1);
    device("1-1.2", "16d0", "1098");
    device("1-1.3", "16d0", "127e");
    std::fs::create_dir_all(devices.join("1-1.1:1.0")).unwrap();
    assert_eq!(count_sindens(dir.path()), 2);
}

#[test]
fn each_failure_has_its_own_message() {
    let messages = [
        Error::NotInstalled.user_message(),
        Error::NoModules {
            release: RELEASE.to_owned(),
        }
        .user_message(),
        Error::Vermagic {
            file: "mc.ko".to_owned(),
            found: String::new(),
        }
        .user_message(),
        Error::Load {
            file: "mc.ko".to_owned(),
            error: io::Error::from_raw_os_error(libc::ENOEXEC),
        }
        .user_message(),
    ];
    for (i, a) in messages.iter().enumerate() {
        assert!(a.starts_with("SINDEN LIGHTGUN: "), "{a}");
        for b in &messages[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert!(messages[0].contains("OPTIONAL DATABASES"));
    assert!(messages[1].contains(RELEASE));
    assert!(messages[2].contains("NOTHING WAS LOADED"));
    // a file refused before it is read says what the kernel's own
    // refusal says (the log names the file and the check)
    assert_eq!(
        Error::Rejected {
            path: "/media/fat/linux_modules/x/y/mc.ko".to_owned(),
            why: "a symbolic link",
        }
        .user_message(),
        messages[3]
    );
    for e in [
        Error::BadManifest(String::new()),
        Error::OtherKernel {
            manifest: String::new(),
            running: String::new(),
        },
        Error::BadModule {
            file: String::new(),
        },
    ] {
        assert_eq!(e.user_message(), messages[2]);
    }
}

#[test]
fn jobs_follow_the_guns() {
    let _g = crate::core::test_lock::lock();
    settings::set_bool(OFFERED_SETTING, false);
    let mut s = State::default();
    // no gun: nothing at all
    assert_eq!(next_job(&mut s, 0), None);
    // the first gun: load, and offer the databases
    assert_eq!(
        next_job(&mut s, 1),
        Some(Job::Load {
            modules: true,
            offer: true
        })
    );
    // a change while the worker runs: looked at again after it
    assert_eq!(next_job(&mut s, 2), None);
    assert_eq!(s.worker, Worker::BusyRescan);
    s.worker = Worker::Idle;
    s.offered = true;
    s.loaded = all_ours();
    // a second gun: nothing more
    assert_eq!(next_job(&mut s, 2), None);
    // the last one unplugged: unload
    assert_eq!(next_job(&mut s, 0), Some(Job::Unload(all_ours())));
    assert!(s.loaded.is_empty());
    s.worker = Worker::Idle;
    // a failure is not retried until every gun is unplugged
    s.failed = true;
    assert_eq!(next_job(&mut s, 1), None);
    assert_eq!(next_job(&mut s, 0), None);
    assert!(!s.failed);
    // a kernel with UVC: never a module, the offer once
    let mut s = State {
        builtin: true,
        ..State::default()
    };
    assert_eq!(
        next_job(&mut s, 1),
        Some(Job::Load {
            modules: false,
            offer: true
        })
    );
    // offered on an earlier run (the setting)
    settings::set_bool(OFFERED_SETTING, true);
    let mut s = State {
        builtin: true,
        ..State::default()
    };
    assert_eq!(next_job(&mut s, 1), None);
    settings::set_bool(OFFERED_SETTING, false);
}

#[test]
fn the_databases_not_listed_are_offered() {
    let dir = tempfile::tempdir().unwrap();
    let sections = |dbs: Vec<&CatalogDb>| dbs.iter().map(|d| d.section).collect::<Vec<_>>();
    // no downloader.ini: the modules (the cores have their own offer,
    // `guis::mister::sinden_cores`: never offered twice)
    assert_eq!(
        sections(databases_to_offer(dir.path(), false)),
        [catalog::KERNEL_MODULES_SECTION]
    );
    // a kernel with UVC: nothing
    assert!(databases_to_offer(dir.path(), true).is_empty());
    std::fs::write(
        dir.path().join("downloader.ini"),
        "[distribution_mister]\n\n[misterstation_kernel_modules]\ndb_url = 'https://raw.githubusercontent.com/trois-six/misterstation-kernel-modules/db/db.json.zip'\n",
    )
    .unwrap();
    assert!(databases_to_offer(dir.path(), false).is_empty());
}

#[test]
fn the_offer_replaces_the_not_installed_toast() {
    let dir = tempfile::tempdir().unwrap();
    let system = FakeSystem::default();
    let done = run(
        Job::Load {
            modules: true,
            offer: true,
        },
        &system,
        dir.path(),
    );
    assert!(done.failed && done.message.is_none());
    assert_eq!(done.offer.map(|o| o.len()), Some(1));
    // already offered: the toast says where to enable it
    let done = run(
        Job::Load {
            modules: true,
            offer: false,
        },
        &system,
        dir.path(),
    );
    assert_eq!(done.message, Some(Error::NotInstalled.user_message()));
    assert!(done.offer.is_none());
    // installed: loaded, and the toast says so
    install_good(dir.path());
    let done = run(
        Job::Load {
            modules: true,
            offer: true,
        },
        &system,
        dir.path(),
    );
    assert_eq!(done.loaded, all_ours());
    assert_eq!(
        done.message.as_deref(),
        Some("SINDEN LIGHTGUN: CAMERA DRIVER LOADED")
    );
    let done = run(Job::Unload(all_ours()), &system, dir.path());
    assert!(done.loaded.is_empty());
}

/// Only root and the user running us may own what is loaded as a kernel
/// module.
#[test]
fn the_owner_of_a_module_must_be_trusted() {
    assert!(owner_is_trusted(0));
    let us = rustix::process::geteuid().as_raw();
    assert!(owner_is_trusted(us));
    for other in [1u32, 1000, 65534] {
        assert_eq!(owner_is_trusted(other), other == us);
    }
}

/// A link put in the kernel's folder (or in its path) loads nothing,
/// whatever it points at: the folders are checked, and the files are
/// opened with `O_NOFOLLOW`.
#[test]
fn a_link_in_the_folder_loads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let media_fat = dir.path();
    let modules = module_files();
    let kernel_dir = install_good(media_fat);
    let system = FakeSystem::default();

    // a module replaced by a link to a copy of itself, elsewhere
    let elsewhere = media_fat.join("elsewhere.ko");
    std::fs::write(&elsewhere, &modules[1].1).unwrap();
    let module = kernel_dir.join(modules[1].0);
    std::fs::remove_file(&module).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &module).unwrap();
    match ensure_loaded(&system, media_fat) {
        Err(Error::Rejected { path, why }) => {
            assert!(path.ends_with(modules[1].0), "{path}");
            assert_eq!(why, "a symbolic link");
        }
        r => panic!("{r:?}"),
    }

    // the kernel's folder itself a link to a folder with everything in it
    let other_dir = media_fat.join("other");
    std::fs::rename(&kernel_dir, &other_dir).unwrap();
    std::os::unix::fs::symlink(&other_dir, &kernel_dir).unwrap();
    match ensure_loaded(&system, media_fat) {
        Err(Error::Rejected { path, why }) => {
            assert_eq!(path, kernel_dir.display().to_string());
            assert_eq!(why, "a symbolic link");
        }
        r => panic!("{r:?}"),
    }
    assert!(system.loaded.lock().unwrap().is_empty());
}

/// A module file anyone can write loads nothing, unless the whole mount
/// is writable like that (an exFAT card gives every file the mount's
/// mode: there the bits say nothing).
#[test]
fn a_module_other_users_may_write_loads_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let media_fat = dir.path();
    let modules = module_files();
    let kernel_dir = install_good(media_fat);
    let system = FakeSystem::default();
    let module = kernel_dir.join(modules[2].0);
    std::fs::set_permissions(&module, std::fs::Permissions::from_mode(0o666)).unwrap();
    match ensure_loaded(&system, media_fat) {
        Err(Error::Rejected { path, why }) => {
            assert!(path.ends_with(modules[2].0), "{path}");
            assert_eq!(why, "writable by other users");
        }
        r => panic!("{r:?}"),
    }
    assert!(system.loaded.lock().unwrap().is_empty());

    // the mount point itself writable by everyone: the modes say nothing
    assert!(modes_are_meaningful(media_fat));
    std::fs::set_permissions(media_fat, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(!modes_are_meaningful(media_fat));
    assert!(ensure_loaded(&system, media_fat).is_ok());
    assert_eq!(*system.loaded.lock().unwrap(), [1, 2, 3, 4]);
    std::fs::set_permissions(media_fat, std::fs::Permissions::from_mode(0o700)).unwrap();
}

/// Nothing but a regular file is read as a module.
#[test]
fn a_module_that_is_not_a_regular_file_loads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let media_fat = dir.path();
    let modules = module_files();
    let kernel_dir = install_good(media_fat);
    let system = FakeSystem::default();
    let module = kernel_dir.join(modules[0].0);
    std::fs::remove_file(&module).unwrap();
    // a folder of that name: opening it succeeds, reading it would not
    std::fs::create_dir(&module).unwrap();
    match ensure_loaded(&system, media_fat) {
        Err(Error::Rejected { path, why }) => {
            assert!(path.ends_with(modules[0].0), "{path}");
            assert_eq!(why, "not a regular file");
        }
        r => panic!("{r:?}"),
    }
    assert!(system.loaded.lock().unwrap().is_empty());
}
