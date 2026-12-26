"""Tests of the Downloader database (`just test-tools`)."""

import configparser
import hashlib
import os
import unittest

import downloader_db as d

FILES = {
    "misterstation": b"program",
    "misterstation-menu.rbf": b"core",
    "install.sh": b"install",
    "SHA256SUMS": b"sums",
    "LICENSE": b"MIT",
    "LICENSES/FreeType.txt": b"FTL",
    "THIRD-PARTY-NOTICES.txt": b"notices",
    "mister/es_systems.cfg": b"<systemList/>",
    "mister/misterstation.sh": b"launcher",
    "mister/setup.sh": b"setup",
    "resources/a b/c.png": b"png",
    "tools/convert_videos.py": b"convert",
}
GENERATED = {"misterstation", "misterstation-menu.rbf", "THIRD-PARTY-NOTICES.txt"}


def committed(source):
    back = {v: k for k, v in d.SOURCES.items()}
    rel = back.get(source, source)
    return None if rel in GENERATED else FILES[rel]


class Database(unittest.TestCase):
    def setUp(self):
        self.db, self.assets = d.database(FILES, "v1.2.3", 42, committed)

    def test_each_file_goes_where_the_installer_puts_it(self):
        self.assertEqual(sorted(self.db["files"]), [
            "Scripts/misterstation.sh",
            "misterstation/licenses/LICENSE",
            "misterstation/licenses/LICENSES/FreeType.txt",
            "misterstation/licenses/THIRD-PARTY-NOTICES.txt",
            "misterstation/mister/es_systems.cfg",
            "misterstation/mister/setup.sh",
            "misterstation/misterstation",
            "misterstation/misterstation-menu.rbf",
            "misterstation/resources/a b/c.png",
            "misterstation/tools/convert_videos.py",
        ])

    def test_no_file_of_the_users_is_named(self):
        for path in self.db["files"]:
            self.assertNotIn(".emulationstation", path)

    def test_every_parent_folder_is_listed(self):
        self.assertIn("misterstation/resources/a b", self.db["folders"])
        self.assertIn("Scripts", self.db["folders"])
        for path in self.db["files"]:
            self.assertIn(os.path.dirname(path), self.db["folders"])

    def test_the_sources(self):
        url = {p: e["url"] for p, e in self.db["files"].items()}
        raw = "https://raw.githubusercontent.com/trois-six/misterstation/v1.2.3/"
        self.assertEqual(url["Scripts/misterstation.sh"], raw + "resources/mister/misterstation.sh")
        self.assertEqual(url["misterstation/resources/a b/c.png"], raw + "resources/a%20b/c.png")
        self.assertEqual(url["misterstation/tools/convert_videos.py"], raw + "tools/convert-videos/convert_videos.py")
        self.assertEqual(url["misterstation/misterstation"],
                         "https://github.com/trois-six/misterstation/releases/download/v1.2.3/downloader-misterstation")
        self.assertEqual(self.assets, {"downloader-" + n: FILES[n] for n in GENERATED})

    def test_the_hashes(self):
        entry = self.db["files"]["misterstation/misterstation"]
        self.assertEqual((entry["hash"], entry["size"]), (hashlib.md5(b"program").hexdigest(), 7))

    def test_an_unknown_file_stops_the_release(self):
        with self.assertRaises(SystemExit):
            d.database({**FILES, "surprise": b""}, "v1", 1, committed)

    def test_the_ini_names_the_database(self):
        ini = configparser.ConfigParser()
        ini.read(os.path.join(d.ROOT, d.INI))
        self.assertEqual(ini.sections(), [d.DB_ID])
        self.assertEqual(ini[d.DB_ID]["db_url"],
                         f"https://github.com/{d.REPOSITORY}/releases/latest/download/misterstation.json.zip")


if __name__ == "__main__":
    unittest.main()
