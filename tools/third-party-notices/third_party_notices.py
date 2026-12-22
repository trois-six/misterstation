#!/usr/bin/env python3
"""Generates the third-party notices of one MiSTerStation release binary.

    tools/third-party-notices/third_party_notices.py --target <triple>
        --features <list> --out-dir <dir> [--release <name>]

writes, for the binary built with `--no-default-features --features
<list>` for `<triple>` (the release tarballs' sets, see
scripts/package-release.sh):

* <dir>/THIRD-PARTY-NOTICES.txt: what is linked into the binary besides
  MiSTerStation's own code, with the licence texts: FFmpeg (version,
  configure line, where its source is, how to relink), FreeType (vendored
  in third_party/freetype: its version, upstream commit and patches), musl,
  Rust's standard library, and every crate compiled into the binary
  (from `cargo metadata` for that target and those features, the licence
  files each crate ships in the cargo registry);
* <dir>/THIRD-PARTY-NOTICES-rust-std.html: the Rust standard library's
  COPYRIGHT-library.html, from the toolchain's sysroot.

Offline: `cargo metadata --offline --locked`, so the crates must be in
the cargo registry already (the build of the binary put them there; or
`cargo fetch --locked --target <triple>`). Nothing is downloaded.

It fails (exit 1, every problem listed) when a crate's licence text
cannot be found, when LICENSES/FreeType.txt (or README.md's FreeType
credit) or LICENSES/FFmpeg.txt no longer match the FreeType vendored or
the FFmpeg built, when FFmpeg is
configured with a GPL, version 3 or non-free part, or when a feature
whose notices are not handled here (cec, sdl-bundled) is enabled. The
data some crates embed under other licences (hayro's fonts, CMaps and
ICC profiles, `pdf` feature) is covered by a LICENSES/ file checked
against the crate's version (EMBEDDED_NOTICES).

Python 3 standard library only; the tests are test_third_party_notices.py
(`just test-tools`).
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# Crates that ship no licence file, and where their text comes from:
# "crate:<name>" the licence files of another crate of the same repository,
# "file:<path>" a file inside the crate, "repo:<path>" a file of this
# repository. Used only for a crate without licence files of its own (an
# entry for a crate that ships one is reported as stale).
TEXT_SOURCES = {
    # chd-rs's BSD-3-Clause text, taken from its repository
    "chd": ["repo:LICENSES/chd-rs.txt"],
    # its MIT text, which only its source holds
    "qrcodegen": ["repo:LICENSES/qrcodegen.txt"],
    # crates of the zrip repository, whose LICENSE (MIT) is in zrip's crate
    "zrip-core": ["crate:zrip"],
    "zrip-decode": ["crate:zrip"],
    "zrip-encode": ["crate:zrip"],
    # MIT AND Zlib: the rust-sdl2 repository's MIT (sdl2's LICENSE) and
    # SDL's zlib licence (its bindings are generated from SDL's headers)
    "sdl2-sys": ["crate:sdl2", "file:SDL/LICENSE.txt"],
    # same repository as alloc-no-stdlib, whose LICENSE (BSD-3-Clause)
    # covers it (brotli, `pdf` feature)
    "alloc-stdlib": ["crate:alloc-no-stdlib"],
}

# Crates that embed data under other licences than their own (fonts,
# CMaps, ICC profiles): the LICENSES/ file holding those notices, added to
# the crate's texts. The file names each crate with the version it was
# checked for ("<crate> <version>"): another version must be checked again.
EMBEDDED_NOTICES = {
    "hayro-interpret": "LICENSES/hayro.txt",
    "hayro-jpeg2000": "LICENSES/hayro.txt",
    "hayro-cmap": "LICENSES/hayro.txt",
}

# Features whose third-party notices this generator does not produce: a
# tarball enabling one must add them first (docs/development.md,
# "Feature flags").
UNSUPPORTED_FEATURES = {
    "cec": "links libCEC (GPL-2.0-or-later): the binary would be distributed under the GPL",
    "cec-rpi": "links libCEC (GPL-2.0-or-later) and the Pi firmware's libraries",
    "sdl-bundled": "links SDL2 statically: its notices are not collected here",
}

# The path crate that builds the FreeType vendored in third_party/freetype:
# not listed with the crates, but in a FreeType section of its own.
FREETYPE_CRATE = "misterstation-freetype-sys"

LICENCE_FILE = re.compile(r"^(licen[cs]es?|copying|copyright|notice|unlicense)([._-].*)?$", re.IGNORECASE)
RULE = "=" * 78


class Problems(Exception):
    """Every problem found, reported together."""

    def __init__(self, *problems):
        super().__init__("\n".join(problems))
        self.problems = list(problems)


def cargo_metadata(manifest, target, features):
    """`cargo metadata` of the release build, offline."""
    cargo = os.environ.get("CARGO", "cargo")
    cmd = [cargo, "metadata", "--format-version", "1", "--offline", "--locked",
           "--manifest-path", manifest, "--filter-platform", target,
           "--no-default-features"]
    if features:
        cmd += ["--features", features]
    try:
        out = subprocess.run(cmd, check=True, capture_output=True, text=True)
    except subprocess.CalledProcessError as e:
        raise Problems(f"cargo metadata failed (are the crates of {target} in the cargo registry? "
                        f"`cargo fetch --locked --target {target}`):\n{e.stderr.strip()}") from e
    return json.loads(out.stdout)


def is_proc_macro(pkg):
    return any("proc-macro" in t["kind"] for t in pkg["targets"])


def distributed_packages(meta):
    """The packages compiled into the binary: the root's normal
    dependencies, transitively, except procedural macros and what is
    reachable only through them (build-time code, like build scripts'
    dependencies and dev-dependencies, which are not followed)."""
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen = set()
    stack = [root]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if not any(k["kind"] is None for k in dep["dep_kinds"]):
                continue
            if is_proc_macro(pkgs[dep["pkg"]]):
                continue
            stack.append(dep["pkg"])
    seen.discard(root)
    return sorted((pkgs[i] for i in seen), key=lambda p: (p["name"], version_key(p["version"])))


def version_key(v):
    return [int(x) if x.isdigit() else x for x in re.split(r"[.+-]", v)]


def read_text(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        text = f.read()
    return text.replace("\r\n", "\n").strip("\n") + "\n"


def licence_files(pkg):
    """The licence files a crate ships: LICENSE*, LICENCE*, COPYING*,
    COPYRIGHT*, NOTICE*, UNLICENSE* at its root, the files of a LICENSES/
    folder, and Cargo.toml's `license-file`."""
    root = os.path.dirname(pkg["manifest_path"])
    found = []
    for name in sorted(os.listdir(root)):
        path = os.path.join(root, name)
        if not LICENCE_FILE.match(name) or name.endswith((".rs", ".toml")):
            continue
        if os.path.isdir(path):
            found += [os.path.join(path, f) for f in sorted(os.listdir(path))
                      if os.path.isfile(os.path.join(path, f))]
        elif os.path.isfile(path):
            found.append(path)
    if pkg.get("license_file"):
        path = os.path.join(root, pkg["license_file"])
        if os.path.isfile(path) and path not in found:
            found.append(path)
    return found


def same_repository(a, b):
    def norm(u):
        u = (u or "").lower().rstrip("/")
        return u.removesuffix(".git")
    return bool(a) and norm(a) == norm(b)


def and_terms(expr):
    """Number of top-level AND operands of an SPDX expression ("/" is
    the old OR)."""
    depth = 0
    terms = 1
    for tok in re.findall(r"\(|\)|[^\s()]+", expr or ""):
        if tok == "(":
            depth += 1
        elif tok == ")":
            depth -= 1
        elif tok == "AND" and depth == 0:
            terms += 1
    return terms


def crate_texts(pkg, all_pkgs, repo=REPO):
    """[(label, text)] of one crate; raises Problems when none is found."""
    own = licence_files(pkg)
    name = pkg["name"]
    root = os.path.dirname(pkg["manifest_path"])
    if own:
        if name in TEXT_SOURCES:
            raise Problems(f"{name} {pkg['version']} ships licence files now: "
                            f"remove its TEXT_SOURCES entry")
        texts = [(os.path.relpath(p, root), read_text(p)) for p in own]
    elif name in TEXT_SOURCES:
        texts = []
        for src in TEXT_SOURCES[name]:
            kind, _, arg = src.partition(":")
            if kind == "repo":
                texts.append((f"{arg} (MiSTerStation's repository)", read_text(os.path.join(repo, arg))))
            elif kind == "file":
                path = os.path.join(root, arg)
                if not os.path.isfile(path):
                    raise Problems(f"{name} {pkg['version']}: no {arg} in the crate")
                texts.append((arg, read_text(path)))
            elif kind == "crate":
                others = sorted((p for p in all_pkgs if p["name"] == arg),
                                key=lambda p: version_key(p["version"]))
                if not others or not same_repository(others[-1].get("repository"), pkg.get("repository")):
                    raise Problems(f"{name} {pkg['version']}: no crate {arg} of the same repository "
                                    f"in the build to take its licence from")
                other = others[-1]
                files = licence_files(other)
                if not files:
                    raise Problems(f"{name}: {arg} {other['version']} ships no licence file either")
                oroot = os.path.dirname(other["manifest_path"])
                texts += [(f"{os.path.relpath(p, oroot)} of {arg} {other['version']} (same repository)",
                           read_text(p)) for p in files]
            else:
                raise Problems(f"{name}: bad TEXT_SOURCES entry {src}")
    else:
        raise Problems(f"{name} {pkg['version']} ({pkg.get('license')}): no licence text found in "
                        f"{root}; add the text's source to TEXT_SOURCES in {os.path.relpath(__file__, repo)}")
    if name in EMBEDDED_NOTICES:
        rel = EMBEDDED_NOTICES[name]
        notice = read_text(os.path.join(repo, rel))
        if f"{name} {pkg['version']}" not in re.sub(r"\s+", " ", notice):
            raise Problems(f"{name} {pkg['version']}: {rel} was checked for another version; check "
                           f"the data it embeds and their notices again")
        texts.append((f"{rel} (the data it embeds; MiSTerStation's repository)", notice))
    if len(texts) < and_terms(pkg.get("license")):
        raise Problems(f"{name} {pkg['version']}: licence {pkg.get('license')} needs "
                        f"{and_terms(pkg.get('license'))} texts, found {len(texts)}")
    return texts


def ffmpeg_build(script, target):
    """Version, tarball SHA-256, configure command and the target's
    architecture lines of scripts/build-ffmpeg.sh."""
    with open(script, encoding="utf-8") as f:
        lines = f.read().split("\n")
    info = {}
    for line in lines:
        m = re.match(r"^FFMPEG_(VERSION|SHA256)=(\S+)$", line)
        if m:
            info[m.group(1).lower()] = m.group(2)
    configure = []
    for line in lines:
        if not configure and line.strip() != "./configure \\":
            continue
        configure.append(line.rstrip())
        if not line.rstrip().endswith("\\"):
            break
    arch = []
    for line in lines:
        if not arch and line.strip() != f"{target})":
            continue
        arch.append(line.rstrip())
        if line.strip() == ";;":
            break
    problems = []
    if "version" not in info or "sha256" not in info:
        problems.append(f"{script}: FFMPEG_VERSION or FFMPEG_SHA256 not found")
    if not configure or configure[-1].endswith("\\"):
        problems.append(f"{script}: the ./configure command was not found")
    if not arch or arch[-1].strip() != ";;":
        problems.append(f"{script}: no case for {target}")
    for flag in ("--enable-gpl", "--enable-nonfree", "--enable-version3"):
        if any(flag in line for line in configure + arch):
            problems.append(f"{script}: FFmpeg configured with {flag}: the notice covers the LGPL v2.1 only")
    if problems:
        raise Problems(*problems)
    info["configure"] = configure
    info["arch"] = arch
    return info


def check_ffmpeg_licence(path, version):
    """LICENSES/FFmpeg.txt's notices were collected from one FFmpeg
    series ("the sources of FFmpeg X.Y"): a new series must be checked
    again."""
    text = read_text(path)
    m = re.search(r"sources of\s+FFmpeg (\d+\.\d+)", text)
    series = ".".join(version.split(".")[:2])
    if not m or m.group(1) != series:
        raise Problems(f"{path} was checked against FFmpeg {m.group(1) if m else '?'}, "
                        f"scripts/build-ffmpeg.sh builds {version}: check the notices of the "
                        f"files it compiles again (docs/development.md, \"Release packaging\")")


def freetype_version(pkg):
    """FreeType's version, copyright year, upstream commit and backported
    CVE fixes, from the vendored crate (third_party/freetype): its
    freetype.h, its Cargo.toml's [package.metadata.freetype] upstream and
    the names of its patches/."""
    root = os.path.dirname(pkg["manifest_path"])
    header = os.path.join(root, "freetype2/include/freetype/freetype.h")
    text = read_text(header)
    parts = [re.search(rf"#define FREETYPE_{p}\s+(\d+)", text) for p in ("MAJOR", "MINOR", "PATCH")]
    year = re.search(r"Copyright \(C\) \d+-(\d+)", text)
    if not all(parts) or not year:
        raise Problems(f"{header}: FreeType version not found")
    upstream = ((pkg.get("metadata") or {}).get("freetype") or {}).get("upstream")
    if not upstream:
        raise Problems(f"{pkg['manifest_path']}: no [package.metadata.freetype] upstream")
    patches = os.path.join(root, "patches")
    cves = sorted({m.group(0) for name in (os.listdir(patches) if os.path.isdir(patches) else [])
                   for m in [re.search(r"CVE-\d{4}-\d+", name)] if m and name.endswith(".patch")})
    return {"version": ".".join(m.group(1) for m in parts), "year": year.group(1),
            "upstream": upstream, "cves": cves}


def check_freetype_licence(path, pkg):
    """LICENSES/FreeType.txt must name the FreeType version, its upstream
    commit, the CVE of each backported fix and the FTL credit with its
    year."""
    ft = freetype_version(pkg)
    text = re.sub(r"\s+", " ", read_text(path))
    want = [f"FreeType {ft['version']}", ft["upstream"], *ft["cves"],
            f"copyright © {ft['year']} The FreeType"]
    missing = [w for w in want if w not in text]
    if missing:
        raise Problems(f"{path} does not match the vendored FreeType (missing: {', '.join(missing)})")
    return ft


def rust_std(sysroot=None):
    """`rustc -V` and the path of the standard library's notices."""
    rustc = os.environ.get("RUSTC", "rustc")
    version = subprocess.run([rustc, "-V"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
    if sysroot is None:
        sysroot = subprocess.run([rustc, "--print", "sysroot"], check=True,
                                 stdout=subprocess.PIPE, text=True).stdout.strip()
    path = os.path.join(sysroot, "share", "doc", "rust", "COPYRIGHT-library.html")
    if not os.path.isfile(path):
        raise Problems(f"no {path}: the toolchain's rustc component holds it")
    return version, path


def dedent(lines):
    """Lines without their common leading spaces."""
    common = min(len(line) - len(line.lstrip(" ")) for line in lines if line.strip())
    return [line[common:] for line in lines]


def heading(title):
    return f"{RULE}\n{title}\n{RULE}\n\n"


def wrap(text, indent=""):
    """Simple paragraph wrapping at 72 columns."""
    out = []
    for para in text.strip().split("\n\n"):
        words = para.split()
        line = indent
        for w in words:
            if len(line) + len(w) + 1 > 72 and line.strip():
                out.append(line.rstrip())
                line = indent
            line += w + " "
        out.append(line.rstrip())
        out.append("")
    return "\n".join(out) + "\n"


def generate(meta, target, features, release=None, repo=REPO, sysroot=None):
    """(notice text, path of the Rust std notice); raises Problems."""
    features_set = {f for f in features.split(",") if f}
    problems = [f"feature {f}: {why}" for f, why in UNSUPPORTED_FEATURES.items() if f in features_set]
    pkgs = distributed_packages(meta)
    freetype = next((p for p in pkgs if p["name"] == FREETYPE_CRATE), None)
    pkgs = [p for p in pkgs if p["name"] != FREETYPE_CRATE]
    root_pkg = next(p for p in meta["packages"] if p["id"] == meta["resolve"]["root"])
    repository = root_pkg.get("repository") or ""
    crates = []
    for pkg in pkgs:
        try:
            crates.append((pkg, crate_texts(pkg, meta["packages"], repo)))
        except Problems as e:
            problems += e.problems
    sections = []

    ffmpeg = None
    if "ffmpeg" in features_set:
        try:
            ffmpeg = ffmpeg_build(os.path.join(repo, "scripts", "build-ffmpeg.sh"), target)
            check_ffmpeg_licence(os.path.join(repo, "LICENSES", "FFmpeg.txt"), ffmpeg["version"])
        except Problems as e:
            problems += e.problems
    ft = None
    ft_declarations = []
    if freetype:
        try:
            ft = check_freetype_licence(os.path.join(repo, "LICENSES", "FreeType.txt"), freetype)
            credit = f"copyright © {ft['year']} The FreeType Project"
            if credit not in re.sub(r"\s+", " ", read_text(os.path.join(repo, "README.md"))):
                problems.append(f"README.md lacks the FreeType credit \"{credit}\" (FTL)")
            ft_declarations = crate_texts(freetype, meta["packages"], repo)
        except Problems as e:
            problems += e.problems
    try:
        rustc_version, std_notice = rust_std(sysroot)
    except Problems as e:
        problems += e.problems
    if problems:
        raise Problems(*problems)

    name = root_pkg["name"]
    head = (f"MiSTerStation: third-party notices\n\n"
            f"Release: {release or '(not given)'}\n"
            f"Binary: {name} for {target}, built with --no-default-features "
            f"--features {features or '(none)'}\n\n")
    head += wrap(
        "MiSTerStation is distributed under the MIT licence (LICENSE). The "
        "licences of the code it ports (EmulationStation, pugixml, nanosvg, "
        "SDL2, chd-rs), of the fonts and data in resources/ and of FFmpeg, "
        "FreeType and musl are in LICENSES/. This file lists what is linked "
        "into the binary besides MiSTerStation's own code, with the licence "
        "texts of the Rust crates; it was generated from Cargo.lock by "
        "tools/third-party-notices/third_party_notices.py. Crates used only "
        "while building (build scripts, procedural macros) are not part of "
        "the binary and are not listed.")
    toc = []
    if ffmpeg:
        toc.append("FFmpeg")
    if ft:
        toc.append("FreeType")
    if "musl" in target:
        toc.append("musl libc")
    toc += ["The Rust standard library", f"Rust crates ({len(crates)})", "Licence texts of the Rust crates"]
    head += "Contents:\n\n" + "".join(f"{i}. {t}\n" for i, t in enumerate(toc, 1)) + "\n"
    sections.append(head)

    if ffmpeg:
        v = ffmpeg["version"]
        src_name = f"ffmpeg-{v}.tar.xz"
        body = wrap(
            f"This binary uses FFmpeg {v} (https://ffmpeg.org): its libavformat, "
            "libavcodec, libswscale, libswresample and libavutil libraries, "
            "unmodified, linked statically. FFmpeg is licensed under the GNU "
            "Lesser General Public License version 2.1 or later; this build "
            "enables no GPL, version 3 or non-free part. The LGPL's text, "
            "FFmpeg's LICENSE.md and the notices of FFmpeg's files under other "
            "licences are in LICENSES/FFmpeg.txt.")
        body += wrap(
            f"FFmpeg's source: {src_name} (SHA-256 {ffmpeg['sha256']}), "
            f"attached to this release on {repository}/releases next to this "
            f"tarball, and at https://ffmpeg.org/releases/{src_name}.")
        body += wrap(
            "It was built by scripts/build-ffmpeg.sh of MiSTerStation's source "
            "with this configure command, where $prefix is the install folder, "
            "$bin holds the script's zig compiler wrappers and $nm is llvm-nm:")
        body += "\n".join("    " + line for line in dedent(ffmpeg["configure"])) + "\n\n"
        body += wrap(f"and, for {target}, these settings of the script ($arch, $arch_flags, "
                     "and the zig target and CPU of the compiler wrappers):")
        body += "\n".join("    " + line for line in dedent(ffmpeg["arch"])) + "\n\n"
        if target.startswith("armv7"):
            build = "the cargo zigbuild command of `just build-mister`"
        else:
            build = (f"the cargo zigbuild command of scripts/build-aarch64.sh (which "
                     f"sets FFMPEG_DIR to target/ffmpeg/{target})")
        body += wrap(
            f"Relinking with another FFmpeg: MiSTerStation's complete source is "
            f"public ({repository}, the tag of this release). Install the FFmpeg "
            f"of your choice, modified or not (static libraries and headers), in "
            f"a prefix, as scripts/build-ffmpeg.sh {target} <prefix> does with "
            f"the configure command above, then build MiSTerStation against it "
            f"with FFMPEG_DIR=<prefix> and {build} (docs/development.md).")
        sections.append(heading("FFmpeg") + body)

    if ft:
        fixes = ", ".join(ft["cves"]) or "none"
        body = wrap(
            f"This binary links FreeType {ft['version']} statically, built from "
            f"the sources in third_party/freetype of MiSTerStation's source: "
            f"FreeType's git at commit {ft['upstream']}, with fixes backported "
            f"from later FreeType releases ({fixes}; "
            f"third_party/freetype/patches/), under the FreeType License:")
        body += ("    Portions of this software are copyright © "
                 f"{ft['year']} The FreeType\n    Project (www.freetype.org).  All rights reserved.\n\n")
        body += wrap("The FreeType License and the licences of FreeType's BDF and PCF "
                     "drivers and of its zlib copy are in LICENSES/FreeType.txt.")
        body += wrap(f"The Rust declarations of FreeType's functions ({freetype['name']}, "
                     f"taken from the freetype-sys crate) are under the {freetype.get('license')} "
                     f"licence:")
        body += "".join(f"{label}:\n\n{text.rstrip()}\n\n" for label, text in ft_declarations)
        sections.append(heading("FreeType") + body)

    if "musl" in target:
        sections.append(heading("musl libc") + wrap(
            "This binary links musl (https://musl.libc.org), the C library of "
            f"the {target} target, statically. musl is licensed under the MIT "
            "licence; its COPYRIGHT file is LICENSES/musl.txt."))

    sections.append(heading("The Rust standard library") + wrap(
        f"This binary contains Rust's standard library ({rustc_version}), "
        "licensed under the MIT licence or the Apache License 2.0, with the "
        "dependencies listed in THIRD-PARTY-NOTICES-rust-std.html (the "
        "toolchain's COPYRIGHT-library.html), which holds their notices and "
        "licence texts."))

    text_ids = {}
    texts = []
    lines = [heading(f"Rust crates ({len(crates)})") + wrap(
        "Each crate compiled into this binary, with the licence its Cargo.toml "
        "declares and the licence files it ships, printed once each in the "
        "next section ([n]).")]
    users = {}
    for pkg, ctexts in crates:
        ids = []
        for label, text in ctexts:
            key = hashlib.sha256(text.encode()).hexdigest()
            if key not in text_ids:
                text_ids[key] = len(texts) + 1
                texts.append(text)
            n = text_ids[key]
            ids.append(f"[{n}] {label}")
            users.setdefault(n, []).append(f"{pkg['name']} {pkg['version']}")
        source = f"https://crates.io/crates/{pkg['name']}/{pkg['version']}"
        if pkg.get("repository"):
            source += f" ({pkg['repository']})"
        lines.append(f"{pkg['name']} {pkg['version']}\n"
                     f"  Licence: {pkg.get('license') or '(see its licence file)'}\n"
                     f"  Source: {source}\n"
                     + "".join(f"  Text: {i}\n" for i in ids) + "\n")
    sections.append("".join(lines))

    body = [heading("Licence texts of the Rust crates")]
    for n, text in enumerate(texts, 1):
        body.append(f"[{n}] used by: {', '.join(users[n])}\n{'-' * 78}\n\n{text}\n")
    sections.append("".join(body))
    return "\n".join(s.rstrip("\n") + "\n" for s in sections), std_notice


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--target", required=True, help="Rust target triple (no zig glibc suffix)")
    parser.add_argument("--features", required=True, help="comma-separated features (no default features)")
    parser.add_argument("--out-dir", required=True)
    parser.add_argument("--release", help="release name written in the notice (the tarball's name)")
    parser.add_argument("--manifest-path", default=os.path.join(REPO, "Cargo.toml"))
    args = parser.parse_args(argv)
    try:
        meta = cargo_metadata(args.manifest_path, args.target, args.features)
        text, std_notice = generate(meta, args.target, args.features, args.release)
    except Problems as e:
        sys.stderr.write("third-party notices: cannot generate them:\n")
        for p in e.problems:
            sys.stderr.write(f"  * {p}\n")
        return 1
    os.makedirs(args.out_dir, exist_ok=True)
    with open(os.path.join(args.out_dir, "THIRD-PARTY-NOTICES.txt"), "w", encoding="utf-8") as f:
        f.write(text)
    shutil.copyfile(std_notice, os.path.join(args.out_dir, "THIRD-PARTY-NOTICES-rust-std.html"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
