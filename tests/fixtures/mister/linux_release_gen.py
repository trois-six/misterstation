#!/usr/bin/env python3
"""Writes tests/fixtures/mister/linux_release.7z: a few-KB stand-in for
MiSTer's linux_release_*.7z, laid out like the real one (files/linux/...
plus a member outside files/linux/) and packed like it (BCJ2 + LZMA2 /
LZMA, the coders the release archives use), for tests/mister_linux_7z.rs.

Usage: tests/fixtures/mister/linux_release_gen.py [7z]  (7-Zip's `7z`,
Debian package 7zip). The member contents come from `content` below, which
the test regenerates to compare byte for byte; keep both in step.
"""

import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))

# (path in the archive, seed, length); a length of None is a directory.
MEMBERS = [
    ("files/linux/linux.img", 1, 6144),
    ("files/linux/zImage_dtb", 2, 2048),
    ("files/linux/uboot.img", 3, 1024),
    ("files/linux/gamecontrollerdb/gamecontrollerdb.txt", 4, 512),
    ("files/linux/empty", None, None),
    ("files/MiSTer", 5, 1024),
]


def content(seed, length):
    """xorshift32 bytes, with an x86 `call rel32` opcode (0xE8) every 16
    bytes so that BCJ2 has calls to convert."""
    x = seed * 0x9E3779B9 & 0xFFFFFFFF or 1
    out = bytearray()
    for i in range(length):
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        out.append(0xE8 if i % 16 == 0 else x & 0xFF)
    return bytes(out)


def main():
    seven_zip = sys.argv[1] if len(sys.argv) > 1 else "7z"
    out = os.path.join(HERE, "linux_release.7z")
    with tempfile.TemporaryDirectory() as tmp:
        for name, seed, length in MEMBERS:
            path = os.path.join(tmp, name)
            if length is None:
                os.makedirs(path, exist_ok=True)
                continue
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(content(seed, length))
        if os.path.exists(out):
            os.remove(out)
        subprocess.run(
            [
                seven_zip, "a", "-t7z", "-bd", "-bso0",
                # BCJ2's main stream into LZMA2, its call and jump streams
                # into LZMA, as 7-Zip packs executables with -mf=BCJ2
                "-m0=BCJ2", "-m1=LZMA2:d=64k", "-m2=LZMA:d=64k", "-m3=LZMA:d=64k",
                "-mb0s0:1", "-mb0s1:2", "-mb0s2:3",
                # no timestamps or attributes: the same bytes on every run
                "-mtm-", "-mtc-", "-mta-", "-mtr-",
                out, "files",
            ],
            cwd=tmp,
            check=True,
        )
    print(out, os.path.getsize(out), "bytes")


if __name__ == "__main__":
    main()
