//! Build script (not an ES file).
//!
//! * `cec`: plays the part of ES's CMake `find_package(libCEC)`
//!   (`CMake/Packages/FindlibCEC.cmake`, which asks pkg-config for `libcec`)
//!   and of the `HAVE_LIBCEC` / `_RPI_` link lines of `CMakeLists.txt`.
//! * `ffmpeg`: compiles the FFmpeg shim of the FFmpeg video player
//!   (`src/core/video/ffmpeg_shim.c`) and links FFmpeg, looked up in order:
//!   1. `FFMPEG_DIR`: a prefix with `include/` and static libraries in
//!      `lib/` (what `scripts/build-ffmpeg.sh` installs);
//!   2. for the targets of that script (`armv7-unknown-linux-musleabihf`,
//!      `aarch64-unknown-linux-gnu`), its default prefix,
//!      `target/ffmpeg/<target>`, when it exists;
//!   3. `pkg-config` (the system FFmpeg, linked dynamically).
//! * every build: the known-ids filters of the bundled arcade databases
//!   (`known_ids`, see `src/core/mame_names/known_ids.rs`).
//!
//! Every other build only declares the `cfg`s below.

/// `cfg(neon_asm)`: the software renderer's NEON assembly kernels
/// (`src/core/renderer/software/simd.rs`), built for 32-bit ARM with NEON.
/// Rust exposes no `target_feature = "neon"` cfg on 32-bit ARM (the
/// feature is unstable there), so `.cargo/config.toml` sets this cfg next
/// to `target-cpu=cortex-a9` for the armv7 targets; it is only declared
/// here.
fn neon_asm() {
    println!("cargo::rustc-check-cfg=cfg(neon_asm)");
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    git_version();
    // libCEC's structures change with its major version
    // (`CEC_LIB_VERSION_MAJOR`): see `src/core/cec_input/libcec.rs`
    println!("cargo::rustc-check-cfg=cfg(libcec_ge5)");
    println!("cargo::rustc-check-cfg=cfg(libcec_ge7)");
    println!("cargo::rustc-check-cfg=cfg(libcec_ge8)");
    neon_asm();
    // `cfg(fuzzing)`: set by cargo-fuzz for the fuzz targets (`fuzz/`),
    // which reach a few parsers through entry points compiled only there
    println!("cargo::rustc-check-cfg=cfg(fuzzing)");

    built_string();
    known_ids::write();

    #[cfg(feature = "cec")]
    cec::probe();
    #[cfg(feature = "ffmpeg")]
    ffmpeg::build();
}

#[cfg(feature = "cec")]
mod cec {
    use std::path::PathBuf;

    /// `CEC_MIN_LIB_VERSION` of `cectypes.h`: the oldest libCEC whose
    /// `libcec_configuration` layout the FFI knows.
    const MIN_MAJOR: u32 = 4;
    /// The newest libCEC whose structures were checked.
    const MAX_KNOWN_MAJOR: u32 = 8;

    /// Finds the system libCEC with pkg-config (links `-lcec` and its
    /// dependencies), reads its version from `version.h` like ES's
    /// compile-time `LIBCEC_VERSION_CURRENT`, and writes it to
    /// `$OUT_DIR/libcec_build.rs`.
    pub fn probe() {
        let lib = match pkg_config::Config::new()
            .atleast_version(&format!("{MIN_MAJOR}.0.0"))
            .probe("libcec")
        {
            Ok(lib) => lib,
            Err(e) => panic!(
                "feature `cec` needs the system libCEC (>= {MIN_MAJOR}) and its \
                 pkg-config file (Debian: libcec-dev): {e}"
            ),
        };

        // pkg-config gives either <prefix>/include/libcec or <prefix>/include
        let Some(include_dir) = lib.include_paths.iter().find_map(|dir| {
            [dir.clone(), dir.join("libcec")]
                .into_iter()
                .find(|d| d.join("cectypes.h").exists())
        }) else {
            panic!("libCEC's cectypes.h not found in {:?}", lib.include_paths);
        };
        let version_h = include_dir.join("version.h");
        println!("cargo::rerun-if-changed={}", version_h.display());

        let text = std::fs::read_to_string(&version_h)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", version_h.display()));
        let (major, minor, patch) = current_version(&text)
            .unwrap_or_else(|| panic!("no _LIBCEC_VERSION_CURRENT in {}", version_h.display()));

        if major >= 5 {
            println!("cargo::rustc-cfg=libcec_ge5");
        }
        if major >= 7 {
            println!("cargo::rustc-cfg=libcec_ge7");
        }
        if major >= 8 {
            println!("cargo::rustc-cfg=libcec_ge8");
        }
        if major > MAX_KNOWN_MAJOR {
            println!(
                "cargo::warning=libCEC {major}.{minor}.{patch} is newer than the structures \
                 checked by the FFI ({MAX_KNOWN_MAJOR}.x): run `cargo test --features cec`"
            );
        }

        // LIBCEC_VERSION_TO_UINT, new style numbers (2.3.0 and later)
        let current = (major << 16) | (minor << 8) | patch;
        let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
        std::fs::write(
            out.join("libcec_build.rs"),
            format!(
                "/// `LIBCEC_VERSION_CURRENT` of the libCEC headers built against \
                 ({major}.{minor}.{patch}).\n\
                 pub const LIBCEC_VERSION_CURRENT: u32 = {current:#08x};\n\
                 /// The directory holding libCEC's `cectypes.h`.\n\
                 #[allow(dead_code)]\n\
                 pub const LIBCEC_INCLUDE_DIR: &str = {include_dir:?};\n"
            ),
        )
        .expect("write libcec_build.rs");

        #[cfg(feature = "cec-rpi")]
        {
            // ES links vchiq_arm with libCEC on a legacy Raspberry Pi
            // (BCMHOST), and bcm_host through GLES_EXTRA_LIBRARIES
            println!("cargo::rustc-link-search=native=/opt/vc/lib");
            println!("cargo::rustc-link-lib=dylib=bcm_host");
            println!("cargo::rustc-link-lib=dylib=vchiq_arm");
            println!("cargo::rustc-link-lib=dylib=vcos");
        }
    }

    /// `_LIBCEC_VERSION_CURRENT LIBCEC_VERSION_TO_UINT(major, minor, patch)`.
    fn current_version(text: &str) -> Option<(u32, u32, u32)> {
        let start = text.find("_LIBCEC_VERSION_CURRENT")?;
        let rest = &text[start..];
        let args = &rest[rest.find("LIBCEC_VERSION_TO_UINT(")? + "LIBCEC_VERSION_TO_UINT(".len()..];
        let args = &args[..args.find(')')?];
        let mut it = args.split(',').map(|s| s.trim().parse::<u32>());
        Some((it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?))
    }
}

#[cfg(feature = "ffmpeg")]
mod ffmpeg {
    use std::path::PathBuf;
    use std::process::Command;

    const SHIM: &str = "src/core/video/ffmpeg_shim.c";
    /// In link order.
    const LIBS: [&str; 5] = ["avformat", "avcodec", "swscale", "swresample", "avutil"];
    /// The targets `scripts/build-ffmpeg.sh` builds for.
    const STATIC_TARGETS: [&str; 2] = [
        "armv7-unknown-linux-musleabihf",
        "aarch64-unknown-linux-gnu",
    ];

    pub fn build() {
        println!("cargo:rerun-if-changed={SHIM}");
        println!("cargo:rerun-if-env-changed=FFMPEG_DIR");

        let target = std::env::var("TARGET").unwrap_or_default();
        let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        // The default prefix may appear after a first build (the script is
        // run later): watch it so the link flags follow.
        println!(
            "cargo:rerun-if-changed={}",
            manifest
                .join("target/ffmpeg")
                .join(&target)
                .join("lib/libavcodec.a")
                .display()
        );
        let prefix = std::env::var_os("FFMPEG_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                let p = manifest.join("target/ffmpeg").join(&target);
                (STATIC_TARGETS.contains(&target.as_str()) && p.join("lib/libavcodec.a").exists())
                    .then_some(p)
            });

        let mut cc = cc::Build::new();
        cc.file(SHIM).warnings(false).opt_level(2);

        match prefix {
            Some(prefix) => {
                cc.include(prefix.join("include"));
                cc.compile("ms_ffmpeg_shim");
                println!(
                    "cargo:rustc-link-search=native={}",
                    prefix.join("lib").display()
                );
                for lib in LIBS {
                    println!("cargo:rustc-link-lib=static={lib}");
                }
            }
            None => {
                let pkgs = LIBS.map(|l| format!("lib{l}"));
                let cflags = pkg_config(&["--cflags"], &pkgs);
                for flag in cflags.split_whitespace() {
                    if let Some(dir) = flag.strip_prefix("-I") {
                        cc.include(dir);
                    }
                }
                cc.compile("ms_ffmpeg_shim");
                let libs = pkg_config(&["--libs"], &pkgs);
                for flag in libs.split_whitespace() {
                    if let Some(dir) = flag.strip_prefix("-L") {
                        println!("cargo:rustc-link-search=native={dir}");
                    } else if let Some(lib) = flag.strip_prefix("-l") {
                        println!("cargo:rustc-link-lib={lib}");
                    }
                }
            }
        }
    }

    fn pkg_config(args: &[&str], pkgs: &[String]) -> String {
        let pkg_config = std::env::var("PKG_CONFIG").unwrap_or_else(|_| "pkg-config".into());
        let out = Command::new(&pkg_config)
            .args(args)
            .args(pkgs)
            .output()
            .unwrap_or_else(|e| {
                panic!("feature `ffmpeg`: cannot run {pkg_config} ({e}); install the FFmpeg development packages or set FFMPEG_DIR")
            });
        if !out.status.success() {
            panic!(
                "feature `ffmpeg`: FFmpeg not found by {pkg_config}: {}\nInstall libavformat-dev, libavcodec-dev, libswscale-dev and libswresample-dev, or set FFMPEG_DIR (scripts/build-ffmpeg.sh)",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

/// `PROGRAM_BUILT_STRING` of `EmulationStation.h` is `__DATE__ " - "
/// __TIME__`, e.g. `Nov  1 2026 - 04:12:31` (day padded with a space).
/// `SOURCE_DATE_EPOCH` makes it reproducible.
fn built_string() {
    println!("cargo::rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let secs: i64 = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64)
        });
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant), UTC
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    println!(
        "cargo::rustc-env=MISTERSTATION_BUILT_STRING={} {:>2} {} - {:02}:{:02}:{:02}",
        MONTHS[(month - 1) as usize],
        day,
        year,
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    );
}

/// `MISTERSTATION_GIT_SHA`: the abbreviated commit the binary is built from
/// (`git rev-parse --short=7 HEAD`), or `unknown` outside a git checkout
/// (a source tarball). Rebuilt when HEAD or the branch it points to moves.
/// A `MISTERSTATION_GIT_SHA` set in the environment is used as is and HEAD
/// is not watched: verification builds set it so that a commit touching
/// only documentation does not recompile every configuration.
fn git_version() {
    println!("cargo::rerun-if-env-changed=MISTERSTATION_GIT_SHA");
    if let Ok(sha) = std::env::var("MISTERSTATION_GIT_SHA") {
        println!("cargo::rustc-env=MISTERSTATION_GIT_SHA={sha}");
        return;
    }
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let sha = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    println!("cargo::rustc-env=MISTERSTATION_GIT_SHA={sha}");
    if let Some(head) = git(&["rev-parse", "--git-path", "HEAD"]) {
        println!("cargo::rerun-if-changed={head}");
    }
    if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&["rev-parse", "--git-path", &reference])
    {
        println!("cargo::rerun-if-changed={path}");
    }
}

/// The known-ids filters of `src/core/mame_names/known_ids.rs`, made from
/// the bundled arcade databases (`resources/`) as Bloom filters in
/// `$OUT_DIR/known_ids.bin`: every name a lookup can find (the
/// `<mamename>`, `<bios>` and `<device>` texts, every `id` of
/// `arcaderoms.xml`, the `id`s of `gamesdb.xml`'s arcade systems), and
/// every BIOS or device set (`<bios>`, `<device>`, the `arcaderoms.xml`
/// elements with a `bios` or `device` attribute). The names are taken
/// generously (also trimmed, with their references decoded): an extra name
/// only makes a lookup read the files, as without the filter. A test
/// checks that every name the program's own readers find is in them.
mod known_ids {
    use std::path::Path;

    include!("src/core/mame_names/known_ids_hash.rs");

    const FILES: [&str; 5] = [
        "mamenames.xml",
        "mamebioses.xml",
        "mamedevices.xml",
        "arcaderoms.xml",
        "gamesdb.xml",
    ];
    /// Bits per name of the listed names' and of the BIOS and device sets'
    /// filters, and their hash count: about one false "maybe" in 3 million
    /// unlisted names, one in 500 million names of no such set (a library
    /// names hundreds of files through them, and a single false "maybe"
    /// reads the databases).
    const LISTED_BITS: u64 = 32;
    const ASSET_BITS: u64 = 48;
    const HASHES: u32 = 16;

    /// The text between each `open` and the next `close`.
    fn between<'a>(text: &'a str, open: &str, close: &str) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find(open) {
            rest = &rest[at + open.len()..];
            let Some(end) = rest.find(close) else { break };
            out.push(&rest[..end]);
            rest = &rest[end + close.len()..];
        }
        out
    }

    /// The `id` attributes' values in `text`.
    fn ids(text: &str) -> Vec<&str> {
        let mut out = between(text, "id=\"", "\"");
        out.extend(between(text, "id='", "'"));
        out
    }

    /// The references pugixml decodes.
    fn decode(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(amp) = rest.find('&') {
            out.push_str(&rest[..amp]);
            rest = &rest[amp..];
            let Some(semi) = rest.find(';') else { break };
            let entity = &rest[1..semi];
            let c = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            if let Some(c) = c {
                out.push(c);
                rest = &rest[semi + 1..];
            } else {
                out.push('&');
                rest = &rest[1..];
            }
        }
        out.push_str(rest);
        out
    }

    /// The filter of `names` (and their variants), `bits_per_name` bits a
    /// name: its bit count and bits.
    fn filter(names: &[&str], bits_per_name: u64) -> (u64, Vec<u8>) {
        let mut all: Vec<String> = Vec::with_capacity(names.len() * 2);
        for name in names {
            for variant in [*name, name.trim_matches([' ', '\t', '\r', '\n'])] {
                all.push(variant.to_owned());
                if variant.contains('&') {
                    all.push(decode(variant));
                }
            }
        }
        all.sort_unstable();
        all.dedup();
        let bits = (all.len().max(1) as u64 * bits_per_name).div_ceil(64) * 64;
        let mut set = vec![0u8; usize::try_from(bits / 8).expect("filter size")];
        for name in &all {
            for i in known_ids_positions(name.as_bytes(), bits, HASHES) {
                set[usize::try_from(i / 8).expect("bit index")] |= 1 << (i % 8);
            }
        }
        (bits, set)
    }

    pub fn write() {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"))
            .join("known_ids.bin");
        let dir = Path::new("resources");
        let mut texts = Vec::new();
        for file in FILES {
            let path = dir.join(file);
            println!("cargo::rerun-if-changed={}", path.display());
            if let Ok(bytes) = std::fs::read(&path) {
                texts.push(bytes);
            } else {
                // no filter: every lookup reads the files
                std::fs::write(&out, b"").expect("write known_ids.bin");
                return;
            }
        }
        let text = |i: usize| std::str::from_utf8(&texts[i]).unwrap_or("");
        let (names, bioses, devices, roms, games) = (text(0), text(1), text(2), text(3), text(4));

        let mut assets = between(bioses, "<bios>", "</bios>");
        assets.extend(between(devices, "<device>", "</device>"));
        for element in between(roms, "<rom", ">") {
            if element.contains("bios") || element.contains("device") {
                assets.extend(ids(element));
            }
        }
        let mut listed = between(names, "<mamename>", "</mamename>");
        listed.extend(assets.iter().copied());
        listed.extend(ids(roms));
        for system in between(games, "<system ", "</system>") {
            let tag = system.split('>').next().unwrap_or("");
            if tag.contains("arcade") {
                listed.extend(ids(system));
            }
        }

        let mut data = Vec::new();
        data.extend_from_slice(b"KIDS");
        data.extend_from_slice(&HASHES.to_le_bytes());
        for bytes in &texts {
            data.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        }
        for (names, bits_per_name) in [(&listed, LISTED_BITS), (&assets, ASSET_BITS)] {
            let (bits, set) = filter(names, bits_per_name);
            data.extend_from_slice(&bits.to_le_bytes());
            data.extend_from_slice(&set);
        }
        std::fs::write(&out, data).expect("write known_ids.bin");
    }
}
