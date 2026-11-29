#!/usr/bin/env python3
"""Tests of third_party_notices.py (python3 -m unittest discover -s
tools/third-party-notices; `just test-tools`).

The unit tests build fake crates under the repository's target/ (never
in the system's temporary folder). test_shipped_tarballs runs the
generator on the two release sets (scripts/package-release.sh) with the
real Cargo.lock: it fails when a crate compiled into a release binary
has no licence text. It runs `cargo fetch --locked --target <triple>`
first, which downloads nothing when the crates are already in the cargo
registry.
"""

import os
import re
import shutil
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import third_party_notices as tpn

REPO = os.path.dirname(os.path.dirname(HERE))
BASE = os.path.join(REPO, "target", "third-party-notices-tests")



def justfile_features(kind):
    """The justfile's <kind>_features, as scripts/package-release.sh
    reads them."""
    with open(os.path.join(REPO, "justfile"), encoding="utf-8") as f:
        for line in f:
            m = re.match(rf'^{kind}_features := "(.*)"$', line.rstrip("\n"))
            if m:
                return m.group(1)
    raise AssertionError(f"no {kind}_features in the justfile")


# The release tarballs' sets, and the Pi's with `pdf` whatever the
# justfile says (hayro's embedded data).
SHIPPED = [
    ("armv7-unknown-linux-musleabihf", justfile_features("mister")),
    ("aarch64-unknown-linux-gnu", justfile_features("pi")),
]
if "pdf" not in SHIPPED[1][1].split(","):
    SHIPPED.append(("aarch64-unknown-linux-gnu", SHIPPED[1][1] + ",pdf"))


class Fake:
    """A fake `cargo metadata` and its crates on disk."""

    def __init__(self, test):
        self.dir = os.path.join(BASE, test.id().rsplit(".", 1)[-1])
        shutil.rmtree(self.dir, ignore_errors=True)
        os.makedirs(self.dir)
        self.packages = []
        self.nodes = {}
        self.root = self.crate("root", license="MIT", files={"LICENSE": "root"})

    def crate(self, name, version="1.0.0", license="MIT", files=None, kind="lib", repository=None,
              license_file=None):
        pid = f"{name} {version}"
        path = os.path.join(self.dir, f"{name}-{version}")
        os.makedirs(path, exist_ok=True)
        for rel, text in (files or {}).items():
            os.makedirs(os.path.dirname(os.path.join(path, rel)), exist_ok=True)
            with open(os.path.join(path, rel), "w", encoding="utf-8") as f:
                f.write(text)
        self.packages.append({
            "id": pid, "name": name, "version": version, "license": license,
            "license_file": license_file, "repository": repository,
            "manifest_path": os.path.join(path, "Cargo.toml"),
            "targets": [{"kind": [kind]}],
        })
        self.nodes[pid] = []
        return pid

    def dep(self, parent, child, kind=None):
        self.nodes[parent].append({"pkg": child, "dep_kinds": [{"kind": kind, "target": None}]})

    def meta(self):
        return {
            "packages": self.packages,
            "resolve": {"root": self.root,
                        "nodes": [{"id": i, "deps": d} for i, d in self.nodes.items()]},
        }

    def pkg(self, pid):
        return next(p for p in self.packages if p["id"] == pid)

    def sysroot(self):
        doc = os.path.join(self.dir, "sysroot", "share", "doc", "rust")
        os.makedirs(doc, exist_ok=True)
        with open(os.path.join(doc, "COPYRIGHT-library.html"), "w", encoding="utf-8") as f:
            f.write("<html>std</html>")
        return os.path.join(self.dir, "sysroot")


class WalkTest(unittest.TestCase):
    def test_only_normal_dependencies_outside_proc_macros(self):
        f = Fake(self)
        lib = f.crate("lib", files={"LICENSE": "x"})
        deep = f.crate("deep", files={"LICENSE": "x"})
        f.dep(f.root, lib)
        f.dep(lib, deep)
        f.dep(f.root, f.crate("devonly"), kind="dev")
        f.dep(f.root, f.crate("buildonly"), kind="build")
        mac = f.crate("macro", kind="proc-macro")
        f.dep(f.root, mac)
        f.dep(mac, f.crate("macro-dep"))
        names = [p["name"] for p in tpn.distributed_packages(f.meta())]
        self.assertEqual(names, ["deep", "lib"])


class LicenceFilesTest(unittest.TestCase):
    def test_patterns(self):
        f = Fake(self)
        pid = f.crate("c", files={
            "LICENSE-MIT": "m", "LICENSE-APACHE.md": "a", "COPYING": "c", "UNLICENSE": "u",
            "license": "l", "NOTICE": "n", "LICENSES/MIT.txt": "dir", "license.rs": "code",
            "README.md": "r", "docs/TERMS": "t",
        }, license_file="docs/TERMS")
        got = sorted(os.path.relpath(p, os.path.dirname(f.pkg(pid)["manifest_path"]))
                     for p in tpn.licence_files(f.pkg(pid)))
        self.assertEqual(got, sorted(["LICENSE-MIT", "LICENSE-APACHE.md", "COPYING", "UNLICENSE",
                                      "license", "NOTICE", os.path.join("LICENSES", "MIT.txt"),
                                      os.path.join("docs", "TERMS")]))

    def test_and_terms(self):
        self.assertEqual(tpn.and_terms("MIT OR Apache-2.0"), 1)
        self.assertEqual(tpn.and_terms("MIT/Apache-2.0"), 1)
        self.assertEqual(tpn.and_terms("Apache-2.0 AND ISC"), 2)
        self.assertEqual(tpn.and_terms("(MIT OR Apache-2.0) AND Unicode-3.0"), 2)
        self.assertEqual(tpn.and_terms("(MIT AND Zlib) OR Apache-2.0"), 1)


class CrateTextsTest(unittest.TestCase):
    def test_missing_text_fails(self):
        f = Fake(self)
        pid = f.crate("bare", files={"README.md": "no licence"})
        with self.assertRaises(tpn.Problems) as e:
            tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertIn("bare 1.0.0", e.exception.problems[0])
        self.assertIn("TEXT_SOURCES", e.exception.problems[0])

    def test_missing_and_term_fails(self):
        f = Fake(self)
        pid = f.crate("half", license="Apache-2.0 AND ISC", files={"LICENSE": "apache only"})
        with self.assertRaises(tpn.Problems) as e:
            tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertIn("needs 2 texts", e.exception.problems[0])

    def test_text_from_a_crate_of_the_same_repository(self):
        f = Fake(self)
        f.crate("zrip", files={"LICENSE": "zrip mit"}, repository="https://github.com/paddor/zrip")
        pid = f.crate("zrip-core", repository="https://github.com/Paddor/zrip.git")
        texts = tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertEqual([t for _, t in texts], ["zrip mit\n"])
        self.assertIn("of zrip 1.0.0 (same repository)", texts[0][0])

    def test_text_from_another_repository_fails(self):
        f = Fake(self)
        f.crate("zrip", files={"LICENSE": "zrip mit"}, repository="https://example.org/other")
        pid = f.crate("zrip-core", repository="https://github.com/paddor/zrip")
        with self.assertRaises(tpn.Problems):
            tpn.crate_texts(f.pkg(pid), f.packages)

    def test_stale_text_source_fails(self):
        f = Fake(self)
        pid = f.crate("chd", files={"LICENSE": "now shipped"})
        with self.assertRaises(tpn.Problems) as e:
            tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertIn("remove its TEXT_SOURCES entry", e.exception.problems[0])

    def test_embedded_data_notice(self):
        f = Fake(self)
        with open(os.path.join(REPO, "LICENSES", "hayro.txt"), encoding="utf-8") as h:
            version = re.search(r"hayro-cmap (\d+\.\d+\.\d+)", h.read()).group(1)
        pid = f.crate("hayro-cmap", version=version, license="Apache-2.0 OR MIT", files={"LICENSE-MIT": "m"})
        texts = tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertEqual(len(texts), 2)
        self.assertIn("Adobe", texts[1][1])
        pid = f.crate("hayro-cmap", version="99.0.0", files={"LICENSE-MIT": "m"})
        with self.assertRaises(tpn.Problems) as e:
            tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertIn("checked for another version", e.exception.problems[0])

    def test_text_from_the_repository_and_a_crate_file(self):
        f = Fake(self)
        pid = f.crate("chd", license="BSD-3-Clause")
        texts = tpn.crate_texts(f.pkg(pid), f.packages)
        self.assertIn("LICENSES/chd-rs.txt", texts[0][0])
        self.assertIn("BSD 3-Clause", texts[0][1])
        f.crate("sdl2", files={"LICENSE": "sdl2 mit"}, repository="https://github.com/Rust-SDL2/rust-sdl2")
        pid = f.crate("sdl2-sys", license="MIT AND Zlib", files={"SDL/LICENSE.txt": "zlib"},
                      repository="https://github.com/rust-sdl2/rust-sdl2")
        self.assertEqual([t for _, t in tpn.crate_texts(f.pkg(pid), f.packages)], ["sdl2 mit\n", "zlib\n"])


class FfmpegTest(unittest.TestCase):
    def script(self, test, configure_extra=""):
        d = os.path.join(BASE, test)
        os.makedirs(d, exist_ok=True)
        path = os.path.join(d, "build-ffmpeg.sh")
        with open(path, "w", encoding="utf-8") as f:
            f.write("FFMPEG_VERSION=9.1.0\nFFMPEG_SHA256=abc\ncase $target in\n"
                    "  armv7-unknown-linux-musleabihf)\n    arch=arm\n    ;;\nesac\n"
                    f"./configure \\\n  --enable-static \\\n{configure_extra}  --extra-cflags=\"-O2\"\nmake\n")
        return path

    def test_real_script(self):
        script = os.path.join(REPO, "scripts", "build-ffmpeg.sh")
        with open(script, encoding="utf-8") as f:
            text = f.read()
        for target, _ in SHIPPED:
            info = tpn.ffmpeg_build(script, target)
            self.assertIn(f"FFMPEG_VERSION={info['version']}\n", text)
            self.assertIn(f"FFMPEG_SHA256={info['sha256']}\n", text)
            self.assertEqual(info["configure"][0].strip(), "./configure \\")
            self.assertFalse(info["configure"][-1].endswith("\\"))
            self.assertEqual(info["arch"][0].strip(), f"{target})")
            tpn.check_ffmpeg_licence(os.path.join(REPO, "LICENSES", "FFmpeg.txt"), info["version"])

    def test_parsed_from_the_variables(self):
        info = tpn.ffmpeg_build(self.script("parsed"), "armv7-unknown-linux-musleabihf")
        self.assertEqual((info["version"], info["sha256"]), ("9.1.0", "abc"))
        self.assertEqual(info["configure"], ["./configure \\", "  --enable-static \\", "  --extra-cflags=\"-O2\""])
        self.assertEqual(info["arch"], ["  armv7-unknown-linux-musleabihf)", "    arch=arm", "    ;;"])

    def test_gpl_refused(self):
        for flag in ("--enable-gpl", "--enable-nonfree", "--enable-version3"):
            with self.assertRaises(tpn.Problems) as e:
                tpn.ffmpeg_build(self.script("gpl", f"  {flag} \\\n"), "armv7-unknown-linux-musleabihf")
            self.assertIn(flag, e.exception.problems[0])

    def test_unknown_target_refused(self):
        with self.assertRaises(tpn.Problems):
            tpn.ffmpeg_build(self.script("target"), "x86_64-unknown-linux-gnu")

    def test_new_series_needs_a_new_check(self):
        licence = os.path.join(REPO, "LICENSES", "FFmpeg.txt")
        with self.assertRaises(tpn.Problems):
            tpn.check_ffmpeg_licence(licence, "99.1.0")


class FreetypeTest(unittest.TestCase):
    def test_real_vendored_tree(self):
        """LICENSES/FreeType.txt and README.md match third_party/freetype."""
        pkg = {"name": tpn.FREETYPE_CRATE, "manifest_path": os.path.join(REPO, "third_party", "freetype",
                                                                          "Cargo.toml"),
               "metadata": {"freetype": {"upstream": "37cefe33b284d0bad4ec52bcccc1a8c2d8704340"}}}
        with open(pkg["manifest_path"], encoding="utf-8") as f:
            self.assertIn(f'upstream = "{pkg["metadata"]["freetype"]["upstream"]}"', f.read())
        ft = tpn.check_freetype_licence(os.path.join(REPO, "LICENSES", "FreeType.txt"), pkg)
        self.assertEqual(ft["version"], "2.13.2")
        self.assertEqual(ft["cves"], ["CVE-2026-23865", "CVE-2026-95512"])
        with open(os.path.join(REPO, "README.md"), encoding="utf-8") as f:
            readme = re.sub(r"\s+", " ", f.read())
        self.assertIn(f"copyright © {ft['year']} The FreeType Project", readme)

    def fake(self, test, licence):
        f = Fake(self)
        pid = f.crate(tpn.FREETYPE_CRATE, files={
            "LICENSE-MIT": "declarations mit",
            "freetype2/include/freetype/freetype.h":
                " * Copyright (C) 1996-2024 by\n#define FREETYPE_MAJOR  2\n"
                "#define FREETYPE_MINOR  13\n#define FREETYPE_PATCH  2\n",
            "patches/0001-CVE-2099-1-a-fix.patch": "",
            "patches/README": "",
        })
        f.pkg(pid)["metadata"] = {"freetype": {"upstream": "abc123"}}
        f.dep(f.root, pid)
        repo = os.path.join(f.dir, "repo")
        os.makedirs(os.path.join(repo, "LICENSES"))
        with open(os.path.join(repo, "LICENSES", "FreeType.txt"), "w", encoding="utf-8") as h:
            h.write(licence)
        with open(os.path.join(repo, "README.md"), "w", encoding="utf-8") as h:
            h.write("Portions of this software are copyright © 2024 The FreeType\nProject.")
        return f, repo

    def test_section_of_its_own(self):
        f, repo = self.fake(self, "FreeType 2.13.2 at abc123, fixed: CVE-2099-1. copyright © 2024 The\nFreeType")
        text, _ = tpn.generate(f.meta(), "aarch64-unknown-linux-gnu", "", repo=repo, sysroot=f.sysroot())
        self.assertIn("FreeType\n===", text)
        self.assertIn("FreeType's git at commit abc123", re.sub(r"\s+", " ", text))
        self.assertIn("CVE-2099-1", text)
        self.assertIn("declarations mit", text)
        self.assertNotIn(f"\n{tpn.FREETYPE_CRATE} 1.0.0", text)
        self.assertIn("Rust crates (0)", text)

    def test_licence_must_match(self):
        f, repo = self.fake(self, "FreeType 2.13.2, copyright © 2024 The FreeType")
        with self.assertRaises(tpn.Problems) as e:
            tpn.generate(f.meta(), "aarch64-unknown-linux-gnu", "", repo=repo, sysroot=f.sysroot())
        self.assertIn("missing: abc123, CVE-2099-1", e.exception.problems[0])


class GenerateTest(unittest.TestCase):
    def test_texts_printed_once(self):
        f = Fake(self)
        for name in ("a", "b"):
            pid = f.crate(name, files={"LICENSE-MIT": f"MIT {name}", "LICENSE-APACHE": "Apache text"})
            f.dep(f.root, pid)
        text, std = tpn.generate(f.meta(), "aarch64-unknown-linux-gnu", "", "rel", sysroot=f.sysroot())
        self.assertEqual(text.count("Apache text"), 1)
        self.assertIn("[1] used by: a 1.0.0, b 1.0.0", text)
        self.assertIn("Release: rel", text)
        self.assertNotIn("musl libc\n", text)
        self.assertNotIn("FFmpeg\n===", text)
        self.assertTrue(std.endswith("COPYRIGHT-library.html"))

    def test_every_problem_reported(self):
        f = Fake(self)
        f.dep(f.root, f.crate("bare1"))
        f.dep(f.root, f.crate("bare2"))
        with self.assertRaises(tpn.Problems) as e:
            tpn.generate(f.meta(), "aarch64-unknown-linux-gnu", "sdl-bundled,cec", sysroot=f.sysroot())
        joined = "\n".join(e.exception.problems)
        for want in ("bare1", "bare2", "feature sdl-bundled", "feature cec"):
            self.assertIn(want, joined)

    def test_missing_std_notice_fails(self):
        f = Fake(self)
        with self.assertRaises(tpn.Problems) as e:
            tpn.generate(f.meta(), "aarch64-unknown-linux-gnu", "", sysroot=os.path.join(f.dir, "none"))
        self.assertIn("COPYRIGHT-library.html", e.exception.problems[0])


class ShippedTest(unittest.TestCase):
    def test_shipped_tarballs(self):
        """Every crate compiled into a release binary has its licence text."""
        for target, features in SHIPPED:
            with self.subTest(target=target, features=features):
                fetch = subprocess.run(
                    [os.environ.get("CARGO", "cargo"), "fetch", "--locked", "--target", target,
                     "--manifest-path", os.path.join(REPO, "Cargo.toml")],
                    check=False, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
                self.assertEqual(fetch.returncode, 0, fetch.stdout)
                out = os.path.join(BASE, "shipped", target + "-" + features.replace(",", "-"))
                self.assertEqual(tpn.main(["--target", target, "--features", features,
                                           "--out-dir", out, "--release", "test"]), 0)
                with open(os.path.join(out, "THIRD-PARTY-NOTICES.txt"), encoding="utf-8") as f:
                    text = f.read()
                flat = re.sub(r"\s+", " ", text)
                for want in ("FreeType's git at commit 37cefe33", "CVE-2026-23865", "CVE-2026-95512"):
                    self.assertIn(want, flat)
                self.assertNotIn("freetype-sys-nopng", flat)
                for want in ("FFmpeg\n", "Portions of this software are copyright ©",
                             "\nring ", "\nwebpki-roots ", "LICENSE-BoringSSL", "CDLA-Permissive-2.0"):
                    self.assertIn(want, text)
                if "pdf" in features.split(","):
                    for want in ("\nhayro-interpret ", "PDFium Authors", "Adobe", "CC0 1.0 Universal"):
                        self.assertIn(want, text)
                self.assertEqual("musl" in target, "musl libc\n===" in text)
                self.assertTrue(os.path.isfile(os.path.join(out, "THIRD-PARTY-NOTICES-rust-std.html")))


if __name__ == "__main__":
    unittest.main()
