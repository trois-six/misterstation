#!/usr/bin/env python3
"""The database that installs a MiSTer release with Downloader or Update_All.

    downloader_db.py TARBALL VERSION OUT_DIR

TARBALL is the release's misterstation-mister-*.tar.gz, VERSION its tag.
Writes OUT_DIR/misterstation.json.zip, OUT_DIR/downloader_misterstation.ini
(the file users copy to the SD card) and OUT_DIR/downloader-*: all release
assets.

Every file has an entry of its own, not a place in one archive: Downloader
replaces such a file by a rename, which works while MiSTerStation runs, and
an update fetches only what changed. A file the repository holds is fetched
from it at VERSION; the others (the program, the menu core, the generated
notices) are the downloader-* assets.

The files go where install.sh puts them, except mister/es_systems.cfg:
Downloader would overwrite one the user edited, so it stays in
misterstation/mister/ and setup.sh, run by the launcher, handles it.
"""

import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
import urllib.parse
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
REPOSITORY = "trois-six/misterstation"
DB_ID = "misterstation"
INI = "resources/mister/downloader_misterstation.ini"

# In the tarball -> in the repository, where the paths differ.
SOURCES = {
    "mister/es_systems.cfg": "resources/mister/es_systems.cfg",
    "mister/misterstation.sh": "resources/mister/misterstation.sh",
    "mister/setup.sh": "resources/mister/setup.sh",
    "tools/convert_videos.py": "tools/convert-videos/convert_videos.py",
    "tools/prepare_offline_update.py": "tools/offline-update/prepare_offline_update.py",
}
# Only for an install by hand.
LEFT_OUT = {"install.sh", "SHA256SUMS"}


def destination(rel):
    """Where Downloader puts the tarball's `rel`, or None."""
    if rel in LEFT_OUT:
        return None
    if rel == "mister/misterstation.sh":
        return "Scripts/misterstation.sh"
    if rel.startswith(("LICENSE", "THIRD-PARTY-NOTICES")):
        return f"misterstation/licenses/{rel}"
    if rel in ("misterstation", "misterstation-menu.rbf") or rel.startswith(("mister/", "resources/", "tools/")):
        return f"misterstation/{rel}"
    raise SystemExit(f"{rel}: no place in the Downloader database")


def tarball_files(path):
    """The files of the tarball, without its top folder."""
    with tarfile.open(path) as tar:
        return {m.name.split("/", 1)[1]: tar.extractfile(m).read() for m in tar if m.isfile()}


def committed(rel):
    """The bytes the commit holds for the repository's file `rel`, or None."""
    p = subprocess.run(["git", "show", f"HEAD:{rel}"], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return p.stdout if p.returncode == 0 else None


def database(files, version, timestamp, committed=committed):
    """The database, and the assets it needs: name -> bytes."""
    entries, folders, assets = {}, set(), {}
    for rel, data in sorted(files.items()):
        dest = destination(rel)
        if dest is None:
            continue
        source = SOURCES.get(rel, rel)
        if committed(source) == data:
            url = f"https://raw.githubusercontent.com/{REPOSITORY}/{version}/{urllib.parse.quote(source)}"
        else:
            name = "downloader-" + os.path.basename(rel)
            if name in assets:
                raise SystemExit(f"two assets named {name}")
            assets[name] = data
            url = f"https://github.com/{REPOSITORY}/releases/download/{version}/{urllib.parse.quote(name)}"
        entries[dest] = {"hash": hashlib.md5(data).hexdigest(), "size": len(data), "url": url}
        while dest := os.path.dirname(dest):
            folders.add(dest)
    return {
        "v": 1,
        "db_id": DB_ID,
        "timestamp": timestamp,
        "files": entries,
        "folders": {f: {} for f in sorted(folders)},
    }, assets


def main():
    if len(sys.argv) != 4:
        raise SystemExit(__doc__)
    tarball, version, out = sys.argv[1:]
    epoch = os.environ.get("SOURCE_DATE_EPOCH") or subprocess.run(
        ["git", "log", "-1", "--format=%ct"], cwd=ROOT, stdout=subprocess.PIPE, text=True, check=True).stdout
    db, assets = database(tarball_files(tarball), version, int(epoch))
    for needed in ("misterstation/misterstation", "misterstation/misterstation-menu.rbf"):
        if needed not in db["files"]:
            print(f"{sys.argv[0]}: {tarball} has no {needed}: not for a release", file=sys.stderr)
    packed = io.BytesIO()
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as z:
        # (a fixed date: the same release gives the same file)
        z.writestr(zipfile.ZipInfo("misterstation.json"), json.dumps(db, indent=1), zipfile.ZIP_DEFLATED)
    assets["misterstation.json.zip"] = packed.getvalue()
    with open(os.path.join(ROOT, INI), "rb") as f:
        assets[os.path.basename(INI)] = f.read()
    os.makedirs(out, exist_ok=True)
    for name, data in assets.items():
        with open(os.path.join(out, name), "wb") as f:
            f.write(data)
    print(f"{out}/misterstation.json.zip: {len(db['files'])} files, {len(assets) - 2} of them release assets")


if __name__ == "__main__":
    main()
