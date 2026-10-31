//! Build script (not an ES file).
//!
//! Only the `cec` feature needs it: it plays the part of ES's CMake
//! `find_package(libCEC)` (`CMake/Packages/FindlibCEC.cmake`, which asks
//! pkg-config for `libcec`) and of the `HAVE_LIBCEC` / `_RPI_` link lines
//! of `CMakeLists.txt`. Every other build only declares the `cfg`s below.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // libCEC's structures change with its major version
    // (`CEC_LIB_VERSION_MAJOR`): see `src/core/cec_input/libcec.rs`
    println!("cargo::rustc-check-cfg=cfg(libcec_ge5)");
    println!("cargo::rustc-check-cfg=cfg(libcec_ge8)");

    #[cfg(feature = "cec")]
    cec::probe();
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
