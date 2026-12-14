#!/usr/bin/env python3
"""Prepares a MiSTerStation offline update folder on a computer.

MiSTerStation's START LOCAL MEDIA UPDATE (SYSTEM SETTINGS > UPDATES) reads
a `misterstation-offline-update` folder at the root of the MiSTer's SD
card or of a USB drive instead of the network. This script fills it on a
computer that has the network:

    python3 prepare_offline_update.py /media/me/USBDRIVE \\
        --ini downloader.ini --misterstation misterstation-v1.0.0-mister.tar.gz

* every database of `downloader.ini` (a copy of the MiSTer's
  `/media/fat/downloader.ini`; without `--ini`, MiSTer Distribution alone,
  as Downloader runs without one) and `--db ID=URL` ones: the database
  file, every file, archive, archive summary and archive member it names,
  and Distribution's Linux release (`--no-linux` leaves it out). Every file
  is checked against its MD5 and size; files already in the folder with
  the right MD5 are kept, so running the script again only fetches what
  changed;
* `--sinden-driver`: the Sinden light gun driver (`driver.lock` and the
  DE10-Nano's program, its SHA-256 checked);
* `--misterstation FILE`: a MiSTerStation release tarball and its
  `.sha256` (computed when missing), copied to the folder (older releases
  there are removed);
* `--update-all`: Update_All's latest `update_all.pyz` (its SHA-256
  checked against the release's `.sha256`), copied to the folder: OPTIONAL
  DATABASES > LOAD THE LIST FROM A FILE reads the list of optional
  databases from it.

Each downloaded file goes to `mirror/<host>/<path of its URL>`, the place
MiSTerStation looks for it; the databases are kept unchanged, so the
MiSTer installs exactly what an online update installs and Downloader's
records stay valid. Download filters are applied on the MiSTer, not here:
the folder holds every file of each database.

Python 3.9 or later, standard library only. The format is described in
docs/MISTER.md ("Offline updates").
"""

import argparse
import configparser
import contextlib
import concurrent.futures
import hashlib
import io
import json
import os
import shutil
import sys
import threading
import urllib.parse
import urllib.request
import zipfile

FOLDER = "misterstation-offline-update"
MIRROR = "mirror"
DISTRIBUTION_ID = "distribution_mister"
DISTRIBUTION_URL = (
    "https://raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip"
)
SINDEN_LOCK_URL = "https://raw.githubusercontent.com/trois-six/sinden-ui/master/driver.lock"
SINDEN_RELEASES_URL = "https://github.com/trois-six/sinden-ui/releases/download"
SINDEN_TARGET = "armv7-unknown-linux-musleabihf-cortex-a9"
UPDATE_ALL_RELEASES_URL = (
    "https://api.github.com/repos/theypsilon/Update_All_MiSTer/releases/latest"
)
UPDATE_ALL_PYZ = "update_all.pyz"
TIMEOUT = 60
CHUNK = 64 * 1024


def open_url(url):
    """A readable answer for `url` (replaced in the tests)."""
    request = urllib.request.Request(url, headers={"User-Agent": "prepare-offline-update"})
    return urllib.request.urlopen(request, timeout=TIMEOUT)


def mirror_path(mirror, url):
    """The file of `url` under `mirror`, as MiSTerStation maps it
    (src/app/mister/system/update/local.rs): the scheme, userinfo, port,
    query and fragment dropped, the host lowercased, the path
    percent-decoded; None for a URL it would refuse."""
    parts = urllib.parse.urlsplit(url)
    if parts.scheme not in ("http", "https"):
        return None
    host = (parts.hostname or "").lower()
    if not host or host in (".", "..") or not all(c.isalnum() or c in ".-_" for c in host):
        return None
    path = urllib.parse.unquote(parts.path)
    out = [mirror, host]
    for part in path.split("/"):
        if not part:
            continue
        if part in (".", "..") or "\0" in part or "\\" in part:
            return None
        out.append(part)
    if len(out) == 2:
        return None
    return os.path.join(*out)


def file_url(base, path):
    """Downloader's `base_files_url + urllib.parse.quote(path)`."""
    if not base or not base.strip():
        return None
    return base + urllib.parse.quote(path)


class Mirror:
    """Downloads into the mirror, checking MD5 (or SHA-256) and size."""

    def __init__(self, folder):
        self.root = os.path.join(folder, MIRROR)
        self.lock = threading.Lock()
        self.fetched = 0
        self.kept = 0
        self.bytes = 0
        self.failed = []
        self.missing_optional = 0

    def path(self, url):
        p = mirror_path(self.root, url)
        if p is None:
            raise ValueError(f"{url}: not an http(s) URL MiSTerStation can map")
        return p

    def get(self, url, md5=None, size=None, sha256=None, optional=False):
        """The file of `url`, downloaded unless it is there with the right
        hash. Returns its path, or None after a failure (recorded unless
        `optional`)."""
        try:
            dest = self.path(url)
            if md5 and os.path.isfile(dest) and digest(dest, "md5") == md5.lower():
                with self.lock:
                    self.kept += 1
                return dest
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            part = dest + ".part"
            h_md5, h_sha = hashlib.md5(), hashlib.sha256()
            got = 0
            with open_url(url) as answer, open(part, "wb") as out:
                while True:
                    chunk = answer.read(CHUNK)
                    if not chunk:
                        break
                    got += len(chunk)
                    if size is not None and got > size:
                        raise ValueError(f"more than {size} bytes")
                    h_md5.update(chunk)
                    h_sha.update(chunk)
                    out.write(chunk)
            if size is not None and got != size:
                raise ValueError(f"{got} bytes, {size} expected")
            if md5 and h_md5.hexdigest() != md5.lower():
                raise ValueError(f"MD5 {h_md5.hexdigest()}, {md5} expected")
            if sha256 and h_sha.hexdigest() != sha256.lower():
                raise ValueError(f"SHA-256 {h_sha.hexdigest()}, {sha256} expected")
            os.replace(part, dest)
            with self.lock:
                self.fetched += 1
                self.bytes += got
            return dest
        except Exception as e:  # noqa: BLE001 - reported, the others go on
            try:
                os.remove(self.path(url) + ".part")
            except (OSError, ValueError):
                pass
            with self.lock:
                if optional:
                    self.missing_optional += 1
                else:
                    self.failed.append(f"{url}: {e}")
            return None


def digest(path, name):
    h = hashlib.new(name)
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(CHUNK), b""):
            h.update(chunk)
    return h.hexdigest()


def read_json(path):
    """A database or summary: JSON, or a zip holding one JSON file."""
    with open(path, "rb") as f:
        data = f.read()
    if data[:2] == b"PK":
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            data = z.read(z.namelist()[0])
    return json.loads(data)


def read_ini(path):
    """`(id, db_url)` of the databases of a `downloader.ini`, as
    Downloader reads them: every section but `[MiSTer]` is a database,
    `[DEFAULT]`'s `db_url` applies to all, Distribution alone when there
    is none."""
    parser = configparser.ConfigParser(strict=False, interpolation=None)
    parser.optionxform = str
    with open(path, encoding="utf-8", errors="replace") as f:
        parser.read_file(f)
    dbs = []
    for section in parser.sections():
        if section.lower() == "mister":
            continue
        url = parser[section].get("db_url", "").strip().strip("\"'")
        if not url and section.lower() == DISTRIBUTION_ID:
            url = DISTRIBUTION_URL
        if url:
            dbs.append((section.lower(), url))
    if not dbs:
        url = parser.defaults().get("db_url", "").strip().strip("\"'") or DISTRIBUTION_URL
        dbs.append((DISTRIBUTION_ID, url))
    return dbs


def database_jobs(db_id, db, include_linux):
    """`(url, md5, size, optional)` of everything a database names."""
    base = db.get("base_files_url", "")
    jobs = []
    for path, desc in (db.get("files") or {}).items():
        url = desc.get("url") or file_url(base, path.lstrip("|"))
        if url:
            jobs.append((url, desc.get("hash"), desc.get("size"), False))
    for desc in (db.get("archives") or {}).values():
        archive = desc.get("archive_file") or {}
        if archive.get("url"):
            jobs.append((archive["url"], archive.get("hash"), archive.get("size"), False))
        summary = desc.get("summary_file") or {}
        if summary.get("url"):
            jobs.append((summary["url"], summary.get("hash"), summary.get("size"), False))
    linux = db.get("linux")
    if include_linux and db_id == DISTRIBUTION_ID and isinstance(linux, dict) and linux.get("url"):
        jobs.append((linux["url"], linux.get("hash"), linux.get("size"), False))
    return jobs


def member_jobs(db, desc, summary):
    """The members of an archive, fetched one by one by the MiSTer when an
    update needs few of them: optional (the archive itself is there)."""
    base = desc.get("base_files_url") or summary.get("base_files_url") or db.get(
        "base_files_url", "")
    jobs = []
    for path, f in (summary.get("files") or {}).items():
        url = f.get("url") or file_url(base, path.lstrip("|"))
        if url:
            jobs.append((url, f.get("hash"), f.get("size"), True))
    return jobs


def run_jobs(mirror, jobs, workers):
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        list(pool.map(lambda j: mirror.get(j[0], md5=j[1], size=j[2], optional=j[3]), jobs))


def add_database(mirror, db_id, db_url, args):
    print(f"{db_id}: {db_url}")
    path = mirror.get(db_url)
    if path is None:
        return
    try:
        db = read_json(path)
    except (ValueError, zipfile.BadZipFile, IndexError) as e:
        mirror.failed.append(f"{db_url}: not a database ({e})")
        return
    jobs = database_jobs(db_id, db, not args.no_linux)
    print(f"  {len(jobs)} files")
    run_jobs(mirror, jobs, args.jobs)
    for desc in (db.get("archives") or {}).values():
        summary = desc.get("summary_inline")
        sf = desc.get("summary_file") or {}
        if summary is None and sf.get("url"):
            p = mirror.path(sf["url"])
            try:
                summary = read_json(p) if os.path.isfile(p) else None
            except (ValueError, zipfile.BadZipFile, IndexError) as e:
                mirror.failed.append(f"{sf['url']}: not a summary ({e})")
        if isinstance(summary, dict) and not args.no_archive_members:
            run_jobs(mirror, member_jobs(db, desc, summary), args.jobs)


def add_sinden_driver(mirror):
    print(f"sinden driver: {SINDEN_LOCK_URL}")
    path = mirror.get(SINDEN_LOCK_URL)
    if path is None:
        return
    try:
        with open(path, encoding="utf-8") as f:
            lock = json.load(f)
        asset = lock["assets"][SINDEN_TARGET]
        url = f"{SINDEN_RELEASES_URL}/{lock['tag']}/{asset['file']}"
    except (ValueError, KeyError, TypeError) as e:
        mirror.failed.append(f"{SINDEN_LOCK_URL}: {e}")
        return
    mirror.get(url, sha256=asset.get("sha256"))


def add_update_all(folder, mirror):
    """Update_All's latest update_all.pyz into `folder`, checked against
    its release's .sha256; a failure is recorded in `mirror.failed`."""
    dest = os.path.join(folder, UPDATE_ALL_PYZ)
    part = dest + ".part"
    try:
        with open_url(UPDATE_ALL_RELEASES_URL) as answer:
            release = json.load(answer)
        assets = {a["name"]: a["browser_download_url"] for a in release["assets"]}
        with open_url(assets[UPDATE_ALL_PYZ + ".sha256"]) as answer:
            expected = answer.read().decode("ascii").split()[0].lower()
        h = hashlib.sha256()
        with open_url(assets[UPDATE_ALL_PYZ]) as answer, open(part, "wb") as out:
            for chunk in iter(lambda: answer.read(CHUNK), b""):
                h.update(chunk)
                out.write(chunk)
        if h.hexdigest() != expected:
            raise ValueError(f"SHA-256 {h.hexdigest()}, {expected} expected")
        os.replace(part, dest)
        print(f"Update_All: {release.get('tag_name', '?')} ({UPDATE_ALL_PYZ})")
    except (OSError, ValueError, KeyError, TypeError, IndexError) as e:
        with contextlib.suppress(OSError):
            os.remove(part)
        mirror.failed.append(f"{UPDATE_ALL_RELEASES_URL}: {e}")


def add_release(folder, tarball):
    name = os.path.basename(tarball)
    if not (name.startswith("misterstation") and name.endswith(".tar.gz")):
        raise SystemExit(f"{tarball}: not a MiSTerStation release (misterstation*.tar.gz)")
    for old in os.listdir(folder):
        if old.startswith("misterstation") and (
                old.endswith(".tar.gz") or old.endswith(".tar.gz.sha256")) and not old.startswith(
                name):
            os.remove(os.path.join(folder, old))
    shutil.copyfile(tarball, os.path.join(folder, name))
    sha = tarball + ".sha256"
    if os.path.isfile(sha):
        shutil.copyfile(sha, os.path.join(folder, name + ".sha256"))
    else:
        with open(os.path.join(folder, name + ".sha256"), "w", encoding="ascii") as f:
            f.write(f"{digest(tarball, 'sha256')}  {name}\n")
    print(f"MiSTerStation release: {name}")


def main(argv=None):
    p = argparse.ArgumentParser(
        description="Prepares a MiSTerStation offline update folder (START LOCAL MEDIA UPDATE).")
    p.add_argument("destination",
                   help="the drive's root or a folder: the files go to its "
                   f"{FOLDER}/ (or to it when it is named so)")
    p.add_argument("--ini", help="a copy of the MiSTer's downloader.ini")
    p.add_argument("--db", action="append", default=[], metavar="ID=URL",
                   help="another database (repeatable)")
    p.add_argument("--no-linux", action="store_true",
                   help="leave Distribution's Linux release out (about 130 MB)")
    p.add_argument("--no-archive-members", action="store_true",
                   help="leave out the archives' single files (smaller; a small "
                   "update of an archive then fails on the MiSTer)")
    p.add_argument("--sinden-driver", action="store_true",
                   help="add the Sinden light gun driver")
    p.add_argument("--misterstation", metavar="TARBALL",
                   help="add a MiSTerStation release (misterstation-*-mister.tar.gz)")
    p.add_argument("--update-all", action="store_true",
                   help="add Update_All's update_all.pyz (the list of optional databases)")
    p.add_argument("--jobs", type=int, default=4, help="parallel downloads (4)")
    args = p.parse_args(argv)

    folder = args.destination
    if os.path.basename(os.path.normpath(folder)) != FOLDER:
        folder = os.path.join(folder, FOLDER)
    os.makedirs(folder, exist_ok=True)
    mirror = Mirror(folder)

    dbs = read_ini(args.ini) if args.ini else []
    for item in args.db:
        db_id, sep, url = item.partition("=")
        if not sep or not url:
            raise SystemExit(f"--db {item}: expected ID=URL")
        dbs.append((db_id.strip().lower(), url.strip()))
    if not (args.ini or args.db or args.misterstation or args.sinden_driver or args.update_all):
        dbs.append((DISTRIBUTION_ID, DISTRIBUTION_URL))
    for db_id, url in dbs:
        if url.startswith("http"):
            add_database(mirror, db_id, url, args)
        else:
            print(f"{db_id}: {url} is a file on the MiSTer, left out")
    if args.sinden_driver:
        add_sinden_driver(mirror)
    if args.misterstation:
        add_release(folder, args.misterstation)
    if args.update_all:
        add_update_all(folder, mirror)

    print(f"{folder}: {mirror.fetched} files downloaded ({mirror.bytes // (1024 * 1024)} MB), "
          f"{mirror.kept} already there"
          + (f", {mirror.missing_optional} optional archive members not found"
             if mirror.missing_optional else ""))
    if mirror.failed:
        print(f"{len(mirror.failed)} FAILED:", file=sys.stderr)
        for f in mirror.failed:
            print(f"  {f}", file=sys.stderr)
        return 1
    print("Copy this folder to the root of the MiSTer's SD card or of a USB drive, then "
          "SYSTEM SETTINGS > UPDATES > START LOCAL MEDIA UPDATE.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
