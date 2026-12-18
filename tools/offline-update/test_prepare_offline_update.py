#!/usr/bin/env python3
"""Tests of prepare_offline_update.py (python3 -m unittest discover -s
tools/offline-update; `just test-tools`).

Offline: the "network" is the updater's fixture server folder
(tests/fixtures/mister-system/update/server, served as
http://fixture.mister.test/ like the Rust tests do), read through a
replaced `open_url`. The folders are made under the repository's target/
(OFFLINE_UPDATE_TEST_DIR to change it), never in the system's temporary
folder.
"""

import contextlib
import hashlib
import io
import json
import os
import shutil
import sys
import unittest
import urllib.parse
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import prepare_offline_update as pou  # noqa: E402

REPO = os.path.dirname(os.path.dirname(HERE))
SERVER = os.path.join(REPO, "tests", "fixtures", "mister-system", "update", "server")
BASE = os.environ.get("OFFLINE_UPDATE_TEST_DIR") or os.path.join(
    REPO, "target", "offline-update-tests")
PREFIX = "http://fixture.mister.test/"

INI = f"""[MiSTer]
filter = !cheats

[distribution_mister]
db_url = {PREFIX}v1/db.json.zip

[other_db]
db_url = {PREFIX}other/db.json
"""


def serve(extra=None):
    """An `open_url` serving the fixture server's folder, `extra` (URL to
    bytes) first."""
    extra = extra or {}

    def open_url(url):
        if url in extra:
            return io.BytesIO(extra[url])
        if not url.startswith(PREFIX):
            raise OSError(f"{url}: no network in the tests")
        path = os.path.join(SERVER, urllib.parse.unquote(url[len(PREFIX):].split("?")[0]))
        if not os.path.isfile(path):
            raise OSError(f"HTTP Error 404: {url}")
        return open(path, "rb")

    return open_url


class Case(unittest.TestCase):
    def setUp(self):
        self.dir = os.path.join(BASE, self.id().rsplit(".", 1)[-1])
        shutil.rmtree(self.dir, ignore_errors=True)
        os.makedirs(self.dir)
        self.ini = os.path.join(self.dir, "downloader.ini")
        with open(self.ini, "w", encoding="utf-8") as f:
            f.write(INI)
        self.folder = os.path.join(self.dir, "usb", pou.FOLDER)

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def run_main(self, *args, extra=None):
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(pou, "open_url", serve(extra)), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = pou.main([os.path.join(self.dir, "usb"), *args])
        return code, out.getvalue(), err.getvalue()

    def mirrored(self, rel):
        return os.path.join(self.folder, pou.MIRROR, "fixture.mister.test", rel)


class MirrorPathTests(unittest.TestCase):
    """The same mapping as MiSTerStation's (local.rs, `urls_map_to_the_mirror`)."""

    def test_urls_map_to_the_mirror(self):
        m = "/u/mirror"
        self.assertEqual(
            pou.mirror_path(m, "https://raw.githubusercontent.com/a/b/db.json.zip"),
            "/u/mirror/raw.githubusercontent.com/a/b/db.json.zip")
        self.assertEqual(
            pou.mirror_path(m, "http://user@Host.example:8080/a%20b/%28c%29.mra?raw=true#x"),
            "/u/mirror/host.example/a b/(c).mra")
        for bad in ["https://h/../etc/passwd", "https://h/a/%2e%2e/b", "https://h/a/..%2fb",
                    "https://../x", "https://h/", "https://h", "https://h/a%00b",
                    "https://h/a%5cb", "ftp://h/a", "https://h%2f/a", "https://[::1]/a"]:
            self.assertIsNone(pou.mirror_path(m, bad), bad)

    def test_file_urls_are_quoted_as_downloader_does(self):
        self.assertEqual(pou.file_url("https://h/b/", "_Arcade/A b&c.mra"),
                         "https://h/b/_Arcade/A%20b%26c.mra")
        self.assertIsNone(pou.file_url(" ", "a"))


class PrepareTests(Case):
    def test_the_databases_and_their_files_are_mirrored(self):
        code, out, err = self.run_main("--ini", self.ini, "--no-linux")
        self.assertEqual(code, 0, out + err)
        for rel in ["v1/db.json.zip", "other/db.json", "files/v1/MiSTer", "files/v1/menu.rbf",
                    "files/v1/_Console/NES_20250101.rbf", "files/other/_Other/tool.rbf",
                    "archives/v1/nes_palettes.zip", "archives/v1/nes_palettes_summary.json.zip",
                    "archives/v1/cheats_nes.zip", "archives/fonts.zip"]:
            self.assertTrue(os.path.isfile(self.mirrored(rel)), rel)
        # the same bytes as the server's
        with open(self.mirrored("files/v1/MiSTer"), "rb") as a, \
                open(os.path.join(SERVER, "files/v1/MiSTer"), "rb") as b:
            self.assertEqual(a.read(), b.read())
        # nothing half-written
        for root, _, files in os.walk(self.folder):
            self.assertFalse([f for f in files if f.endswith(".part")], root)

        # again: what is there with the right MD5 is kept
        code, out, _ = self.run_main("--ini", self.ini, "--no-linux")
        self.assertEqual(code, 0)
        self.assertIn("already there", out)
        self.assertRegex(out, r": [0-9] files downloaded")

    def test_a_missing_or_corrupt_file_fails(self):
        # Distribution's Linux release is not on the fixture server
        code, _, err = self.run_main("--ini", self.ini)
        self.assertEqual(code, 1)
        self.assertIn("linux_release_20261011.7z", err)

        # a file served with other bytes: refused, nothing left
        corrupt = {PREFIX + "files/v1/MiSTer": b"not the program"}
        shutil.rmtree(self.folder)
        code, _, err = self.run_main("--ini", self.ini, "--no-linux", extra=corrupt)
        self.assertEqual(code, 1)
        self.assertIn("files/v1/MiSTer", err)
        self.assertFalse(os.path.exists(self.mirrored("files/v1/MiSTer")))
        self.assertFalse(os.path.exists(self.mirrored("files/v1/MiSTer.part")))

    def test_without_an_ini_distribution_is_mirrored(self):
        self.assertEqual(pou.read_ini(self.ini), [
            ("distribution_mister", PREFIX + "v1/db.json.zip"),
            ("other_db", PREFIX + "other/db.json"),
        ])
        empty = os.path.join(self.dir, "empty.ini")
        with open(empty, "w", encoding="utf-8") as f:
            f.write("[MiSTer]\nverbose = false\n")
        self.assertEqual(pou.read_ini(empty), [("distribution_mister", pou.DISTRIBUTION_URL)])
        code, _, err = self.run_main("--db", f"other_db={PREFIX}other/db.json")
        self.assertEqual(code, 0, err)
        self.assertTrue(os.path.isfile(self.mirrored("files/other/_Other/tool.rbf")))

    def test_a_misterstation_release_is_copied_with_its_checksum(self):
        os.makedirs(self.folder)
        old = os.path.join(self.folder, "misterstation-v0-mister.tar.gz")
        for f in (old, old + ".sha256"):
            with open(f, "w", encoding="ascii") as out:
                out.write("old")
        tarball = os.path.join(self.dir, "misterstation-v1-mister.tar.gz")
        with open(tarball, "wb") as f:
            f.write(b"release")
        code, _, err = self.run_main("--misterstation", tarball)
        self.assertEqual(code, 0, err)
        self.assertEqual(sorted(os.listdir(self.folder)), [
            "misterstation-v1-mister.tar.gz", "misterstation-v1-mister.tar.gz.sha256"])
        with open(os.path.join(self.folder, "misterstation-v1-mister.tar.gz.sha256"),
                  encoding="ascii") as f:
            self.assertEqual(
                f.read(), hashlib.sha256(b"release").hexdigest() + "  misterstation-v1-mister.tar.gz\n")

    def test_a_systems_catalogue_is_copied_with_its_checksum(self):
        os.makedirs(self.folder)
        for old in ("mister-catalogue-1.cfg", "mister-catalogue-1.cfg.sha256", "notes.txt"):
            with open(os.path.join(self.folder, old), "w", encoding="ascii") as out:
                out.write("old")
        catalogue = os.path.join(self.dir, "mister-catalogue-2.cfg")
        with open(catalogue, "wb") as f:
            f.write(b"<systemList/>")
        code, _, err = self.run_main("--catalogue", catalogue)
        self.assertEqual(code, 0, err)
        self.assertEqual(sorted(os.listdir(self.folder)), [
            "mister-catalogue-2.cfg", "mister-catalogue-2.cfg.sha256", "notes.txt"])
        with open(os.path.join(self.folder, "mister-catalogue-2.cfg.sha256"),
                  encoding="ascii") as f:
            self.assertEqual(
                f.read(), hashlib.sha256(b"<systemList/>").hexdigest() + "  mister-catalogue-2.cfg\n")
        other = os.path.join(self.dir, "es_systems.cfg")
        with open(other, "wb") as f:
            f.write(b"x")
        with self.assertRaises(SystemExit):
            self.run_main("--catalogue", other)

    def test_the_sinden_driver_is_mirrored_and_checked(self):
        program = b"#!/bin/sh\necho sinden-driver 1.0.0\n"
        lock = json.dumps({"version": "1.0.0", "tag": "driver-v1.0.0", "assets": {
            pou.SINDEN_TARGET: {"file": "sinden-driver-cortex-a9",
                                "sha256": hashlib.sha256(program).hexdigest()}}}).encode()
        release = f"{pou.SINDEN_RELEASES_URL}/driver-v1.0.0/sinden-driver-cortex-a9"
        code, _, err = self.run_main("--sinden-driver", extra={
            pou.SINDEN_LOCK_URL: lock, release: program})
        self.assertEqual(code, 0, err)
        mirror = os.path.join(self.folder, pou.MIRROR)
        self.assertTrue(os.path.isfile(pou.mirror_path(mirror, pou.SINDEN_LOCK_URL)))
        self.assertTrue(os.path.isfile(pou.mirror_path(mirror, release)))
        # a program that is not the one driver.lock names
        shutil.rmtree(self.folder)
        code, _, err = self.run_main("--sinden-driver", extra={
            pou.SINDEN_LOCK_URL: lock, release: b"other"})
        self.assertEqual(code, 1)
        self.assertIn("SHA-256", err)

    def test_update_all_is_copied_and_checked(self):
        pyz = b"#!/usr/bin/env python3\nPK..."
        dl = "https://github.com/theypsilon/Update_All_MiSTer/releases/download/T/"
        release = json.dumps({"tag_name": "T", "assets": [
            {"name": "update_all.pyz", "browser_download_url": dl + "update_all.pyz"},
            {"name": "update_all.pyz.sha256",
             "browser_download_url": dl + "update_all.pyz.sha256"}]}).encode()
        sha = (hashlib.sha256(pyz).hexdigest() + "  update_all.pyz\n").encode()
        served = {pou.UPDATE_ALL_RELEASES_URL: release, dl + "update_all.pyz": pyz,
                  dl + "update_all.pyz.sha256": sha}
        code, out, err = self.run_main("--update-all", extra=served)
        self.assertEqual(code, 0, err)
        self.assertIn("Update_All: T", out)
        with open(os.path.join(self.folder, pou.UPDATE_ALL_PYZ), "rb") as f:
            self.assertEqual(f.read(), pyz)
        # nothing else: no Distribution without --ini
        self.assertEqual(os.listdir(self.folder), [pou.UPDATE_ALL_PYZ])
        # another file than the release's: refused, the one there is kept
        served[dl + "update_all.pyz"] = b"other"
        code, _, err = self.run_main("--update-all", extra=served)
        self.assertEqual(code, 1)
        self.assertIn("SHA-256", err)
        with open(os.path.join(self.folder, pou.UPDATE_ALL_PYZ), "rb") as f:
            self.assertEqual(f.read(), pyz)
        self.assertFalse(os.path.exists(os.path.join(self.folder, "update_all.pyz.part")))


if __name__ == "__main__":
    unittest.main()
