#!/usr/bin/env python3
"""Tests of convert_videos.py (python3 -m unittest discover -s
tools/convert-videos; `just test-tools`).

Offline: the clips are generated with ffmpeg's `testsrc` and `sine`
sources in a folder under the repository's target/ (CONVERT_VIDEOS_TEST_DIR
to change it), never in the system's temporary folder. Without ffmpeg the
tests that need it print `SKIPPED <test> [ffmpeg]: ...` on stderr and
skip, unless MISTERSTATION_TESTS_REQUIRE names `ffmpeg` (or `all`): they
fail then (docs/development.md, "Tests that skip").
"""

import hashlib
import io
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import convert_videos as cv

REPO = os.path.dirname(os.path.dirname(HERE))
BASE = os.environ.get("CONVERT_VIDEOS_TEST_DIR") or os.path.join(
    REPO, "target", "convert-videos-tests")
SCRIPT = os.path.join(HERE, "convert_videos.py")
FFMPEG = shutil.which("ffmpeg")
FFPROBE = shutil.which("ffprobe")


def required(requirement):
    names = [n.strip() for n in os.environ.get("MISTERSTATION_TESTS_REQUIRE", "").split(",")]
    return "all" in names or requirement in names


def sha(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


class Case(unittest.TestCase):
    needs_ffmpeg = False

    def setUp(self):
        if self.needs_ffmpeg and not (FFMPEG and FFPROBE):
            reason = "ffmpeg and ffprobe not found on the PATH (Debian: ffmpeg)"
            if required("ffmpeg"):
                self.fail(f"required by MISTERSTATION_TESTS_REQUIRE but cannot run: {reason}")
            # on a line of its own (after unittest's progress characters)
            sys.stderr.write(f"\nSKIPPED {self.id()} [ffmpeg]: {reason}\n")
            sys.stderr.flush()
            self.skipTest(reason)
        os.makedirs(BASE, exist_ok=True)
        self.dir = tempfile.mkdtemp(prefix="t-", dir=BASE)
        self.addCleanup(shutil.rmtree, self.dir, True)

    def path(self, *parts):
        p = os.path.join(self.dir, *parts)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        return p

    def touch(self, *parts, data=b"x"):
        p = self.path(*parts)
        with open(p, "wb") as f:
            f.write(data)
        return p

    def clip(self, *parts, size="320x240", rate=25, seconds=1, vcodec="mpeg4", acodec="aac",
             fmt=None, extra=()):
        """A synthetic clip: testsrc (+ sine unless acodec is None)."""
        p = self.path(*parts)
        cmd = [FFMPEG, "-nostdin", "-v", "error", "-y", "-f", "lavfi",
               "-i", f"testsrc=size={size}:rate={rate}:duration={seconds}"]
        if acodec:
            cmd += ["-f", "lavfi", "-i", f"sine=frequency=440:duration={seconds}"]
        cmd += ["-c:v", vcodec] + list(extra)
        cmd += ["-c:a", acodec] if acodec else ["-an"]
        if fmt:
            cmd += ["-f", fmt]
        cmd.append(p)
        subprocess.run(cmd, check=True)
        return p

    def audio_clip(self, *parts):
        p = self.path(*parts)
        subprocess.run([FFMPEG, "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i",
                        "sine=duration=1", "-c:a", "aac", p], check=True)
        return p

    def streams(self, path):
        info = cv.probe(cv.Tools(FFMPEG, FFPROBE), path)
        v = cv.first_video(info)
        a = cv.audio_streams(info)
        return (v.get("codec_name"), int(v["width"]), int(v["height"])) if v else None, \
            [s.get("codec_name") for s in a]

    def run_tool(self, *args):
        out = io.StringIO()
        rc = cv.main(list(args), out=out)
        return rc, out.getvalue()


# --- Pure rules -------------------------------------------------------------


class TestRules(Case):
    def test_target_size(self):
        cases = {
            (1920, 1080): (960, 540),
            (1280, 720): (960, 540),
            (3840, 2160): (960, 540),
            (1600, 900): (960, 540),
            (1440, 1080): (720, 540),  # 4:3 in a 1080 frame
            (1080, 1920): (302, 540),  # portrait, even
            (1000, 540): (960, 518),
            (640, 480): (640, 480),  # kept, never upscaled
            (960, 540): (960, 540),
            (320, 240): (320, 240),
            (641, 481): (640, 480),  # odd sizes even
            (618, 480): (618, 480),
            (961, 541): (958, 540),
            (1921, 1081): (958, 540),
        }
        for (w, h), want in cases.items():
            self.assertEqual(cv.target_size(w, h), want, f"{w}x{h}")

    def test_frames_per_second_and_keyframes(self):
        self.assertEqual(cv.frames_per_second({"avg_frame_rate": "30000/1001"}), 30)
        self.assertEqual(cv.frames_per_second({"avg_frame_rate": "25/1"}), 25)
        fps = cv.frames_per_second
        self.assertEqual(fps({"avg_frame_rate": "0/0", "r_frame_rate": "24/1"}), 24)
        self.assertEqual(fps({"avg_frame_rate": "90000/1", "r_frame_rate": "1000/1"}),
                         cv.DEFAULT_FPS)
        tools = cv.Tools("ffmpeg", "ffprobe")
        stream = {"index": 0, "width": 1920, "height": 1080, "avg_frame_rate": "30000/1001"}
        cmd, size = cv.encode_command(tools, "in.mp4", "in.mp4.mstmp", ".mp4", stream, {}, 1)
        self.assertEqual(size, (960, 540))
        joined = " ".join(cmd)
        for part in ("-map 0:0 -map 0:a?", "-vf scale=960:540", "-c:v mpeg2video", "-q:v 5",
                     "-g 300", "-bf 0", "-c:a copy", "-movflags +faststart", "-f mp4 in.mp4.mstmp"):
            self.assertIn(part, joined)
        stream = {"index": 1, "width": 640, "height": 480, "avg_frame_rate": "25/1"}
        cmd, size = cv.encode_command(tools, "a.mkv", "a.mkv.mstmp", ".mkv", stream, {}, 2, "mp2")
        joined = " ".join(cmd)
        self.assertEqual(size, (640, 480))
        self.assertNotIn("-vf", cmd)
        self.assertNotIn("+faststart", joined)
        for part in ("-map 0:1", "-g 250", "-c:a mp2 -b:a 192k", "-f matroska", "-threads 2"):
            self.assertIn(part, joined)
        # the ipod muxer refuses MPEG-2: .m4v is written by the mp4 muxer
        cmd, _ = cv.encode_command(tools, "a.m4v", "a.m4v.mstmp", ".m4v", stream, {}, 1)
        self.assertIn("-f mp4", " ".join(cmd))

    def test_rotation_swaps_the_size(self):
        stream = {"width": 1920, "height": 1080, "side_data_list": [{"rotation": -90}]}
        self.assertEqual(cv.display_size(stream), (1080, 1920))

    def test_parse_version(self):
        self.assertEqual(cv.parse_version("ffmpeg version 9.0.2-6+b1 Copyright"), (9, 0))
        self.assertEqual(cv.parse_version("ffmpeg version n7.1 Copyright"), (7, 1))
        self.assertEqual(cv.parse_version("ffmpeg version 3.4.8-0ubuntu0.2"), (3, 4))
        self.assertIsNone(cv.parse_version("ffmpeg version 2024-03-04-git-e30369bc1c-full_build"))
        self.assertIsNone(cv.parse_version("ffmpeg version N-112345-gabcdef"))

    def test_missing_ffmpeg_fails_fast(self):
        rc, out = self.run_tool("--ffmpeg", os.path.join(self.dir, "no-ffmpeg"),
                                "--ffprobe", os.path.join(self.dir, "no-ffprobe"), self.dir)
        # a path that does not exist is not found
        self.assertEqual(rc, 2, out)
        self.assertIn("error:", out)
        self.assertIn("Install FFmpeg", out)

    @unittest.skipIf(os.name == "nt", "a shell script stands for ffmpeg")
    def test_old_ffmpeg_fails_fast(self):
        fake = self.path("bin", "ffmpeg")
        with open(fake, "w") as f:
            f.write("#!/bin/sh\necho 'ffmpeg version 3.4.8 Copyright (c) 2000-2020'\n")
        os.chmod(fake, 0o755)
        rc, out = self.run_tool("--ffmpeg", fake, "--ffprobe", fake, self.dir)
        self.assertEqual(rc, 2, out)
        self.assertIn("3.4 is too old", out)


# --- Finding the videos (no ffmpeg needed) ------------------------------------


class TestDiscovery(Case):
    def test_walk_picks_video_extensions(self):
        self.touch("a", "one.mp4")
        self.touch("a", "two.MKV")
        self.touch("b", "three.avi")
        self.touch("b", "four.mov")
        self.touch("b", "five.m4v")
        self.touch("c", "old.webm")
        self.touch("c", "old.flv")
        self.touch("c", "old.ogv")
        self.touch("c", "notes.txt")
        self.touch("c", "image.png")
        self.touch("c", "._one.mp4")  # macOS metadata, not a video
        self.touch("c", "six.mp4.mstmp")  # a leftover
        self.touch("$RECYCLE.BIN", "deleted.mp4")
        self.touch("kept", "x.mp4")  # the --keep-originals folder
        found = cv.Found()
        cv.walk_folder(found, self.dir, {cv.norm_key(os.path.join(self.dir, "kept"))})
        names = sorted(os.path.basename(p) for p, _ in found.videos.values())
        self.assertEqual(names, ["five.m4v", "four.mov", "one.mp4", "three.avi", "two.MKV"])
        self.assertEqual(sorted(os.path.basename(p) for p in found.unsupported),
                         ["old.flv", "old.ogv", "old.webm"])
        self.assertEqual([os.path.basename(v) for v, _ in found.leftovers.values()], ["six.mp4"])

    def test_es_home_gamelists_and_themes(self):
        # an SD card: /media/fat is the folder holding MiSTer
        self.touch("sd", "MiSTer")
        es = self.path("sd", "misterstation", ".emulationstation", "x")[:-2]
        with open(os.path.join(es, "es_systems.cfg"), "w") as f:
            f.write("<systemList>"
                    "<system><name>neogeo</name><path>/media/fat/games/NeoGeo</path></system>"
                    "<system><name>snes</name><path>~/roms/snes</path></system>"
                    "<system><name>usb</name><path>/media/usb0/games/PSX</path></system>"
                    "</systemList>")
        rom = os.path.dirname(self.touch("sd", "games", "NeoGeo", "media", "videos", "mslug.mp4"))
        self.touch("sd", "games", "NeoGeo", "media", "videos", "kof.webm")
        self.touch("sd", "games", "NeoGeo", "unlisted.mp4")  # not referenced: not converted
        with open(self.path("sd", "games", "NeoGeo", "gamelist.xml"), "w") as f:
            f.write("<gameList>"
                    "<game><path>./mslug.zip</path><video>./media/videos/mslug.mp4</video></game>"
                    "<game><path>./kof.zip</path><video>./media/videos/kof.webm</video></game>"
                    "<game><path>./gone.zip</path><video>./media/videos/gone.mp4</video></game>"
                    "<folder><path>./sub</path>"
                    "<video>/media/fat/games/NeoGeo/sub.mkv</video></folder>"
                    "</gameList>")
        self.touch("sd", "games", "NeoGeo", "sub.mkv")
        self.touch("sd", "misterstation", "roms", "snes", "videos", "mario.avi")
        with open(self.path("sd", "misterstation", ".emulationstation", "gamelists", "snes",
                            "gamelist.xml"), "w") as f:
            f.write("<gameList><game><path>./mario.sfc</path>"
                    "<video>~/roms/snes/videos/mario.avi</video></game></gameList>")
        usb = os.path.dirname(self.touch("usb", "games", "PSX", "videos", "ff7.mp4"))
        with open(os.path.join(os.path.dirname(usb), "gamelist.xml"), "w") as f:
            f.write("<gameList><game><path>./ff7.chd</path>"
                    "<video>./videos/ff7.mp4</video></game></gameList>")
        self.touch("sd", "misterstation", ".emulationstation", "themes", "art", "neogeo", "sys.mp4")

        found = cv.Found()
        sd_root = cv.walk_es_home(found, es, [("/media/usb0", self.path("usb", "x")[:-2])], set())
        self.assertEqual(sd_root, self.path("sd", "x")[:-2])
        names = sorted(os.path.basename(p) for p, _ in found.videos.values())
        self.assertEqual(names, ["ff7.mp4", "mario.avi", "mslug.mp4", "sub.mkv", "sys.mp4"])
        self.assertEqual([os.path.basename(p) for p in found.unsupported], ["kof.webm"])
        self.assertEqual(found.missing, ["./media/videos/gone.mp4"])
        self.assertTrue(rom.endswith(os.path.join("NeoGeo", "media", "videos")))


# --- Conversions --------------------------------------------------------------


class TestConvert(Case):
    needs_ffmpeg = True

    def test_skip_rules(self):
        done = self.clip("v", "done.mp4", vcodec="mpeg2video")
        done_hash = sha(done)
        self.audio_clip("v", "sound.mp4")
        self.touch("v", "old.webm")
        self.touch("v", "._done.mp4")
        broken = self.touch("v", "broken.mkv", data=b"not a video at all")
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 1, out)  # the broken file fails
        self.assertEqual(sha(done), done_hash)
        self.assertIn("already MPEG-2: 1", out)
        self.assertIn("no video stream: 1", out)
        self.assertIn("container cannot hold MPEG-2 (.webm, .flv, .ogv): 1", out)
        self.assertIn("old.webm", out)
        self.assertIn("converted:  0", out)
        self.assertIn("broken.mkv: cannot be read", out)
        with open(broken, "rb") as f:
            self.assertEqual(f.read(), b"not a video at all")

    def test_scaling_and_containers(self):
        self.clip("v", "big.mp4", size="1920x1080")
        self.clip("v", "hd.mkv", size="1280x720")
        self.clip("v", "sd.mp4", size="640x480")
        self.clip("v", "odd.mov", size="641x481", vcodec="mpeg4", extra=("-pix_fmt", "yuv420p"))
        self.clip("v", "avi.avi", size="320x240", acodec="mp2")
        self.clip("v", "clip.m4v", size="640x360")
        rc, out = self.run_tool("--jobs", "2", self.dir)
        self.assertEqual(rc, 0, out)
        self.assertIn("converted:  6", out)
        want = {
            "big.mp4": (960, 540, "aac"),
            "hd.mkv": (960, 540, "aac"),
            "sd.mp4": (640, 480, "aac"),
            "odd.mov": (640, 480, "aac"),
            "avi.avi": (320, 240, "mp2"),
            "clip.m4v": (640, 360, "aac"),
        }
        for name, (w, h, audio) in want.items():
            video, audios = self.streams(self.path("v", name))
            self.assertEqual(video, ("mpeg2video", w, h), name)
            self.assertEqual(audios, [audio], name)
        self.assertEqual(sorted(os.listdir(self.path("v", "x")[:-2])), sorted(want))
        # the second run only skips
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 0, out)
        self.assertIn("converted:  0", out)
        self.assertIn("already MPEG-2: 6", out)

    def test_audio_reencoded_when_the_container_refuses_a_copy(self):
        # Matroska content under an .mp4 name: the mp4 muxer refuses pcm_u8
        p = self.clip("v", "mislabelled.mp4", acodec="pcm_u8", fmt="matroska")
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 0, out)
        self.assertIn("audio re-encoded to AAC (the container refused a copy)", out)
        self.assertEqual(self.streams(p), (("mpeg2video", 320, 240), ["aac"]))

    def test_dry_run_changes_nothing(self):
        a = self.clip("v", "a.mp4", size="1280x720")
        b = self.clip("v", "b.mkv", vcodec="mpeg2video")
        leftover = self.touch("v", "c.mp4.mstmp", data=b"partial")
        c = self.clip("v", "c.mp4")
        before = {p: (sha(p), os.stat(p).st_mtime_ns) for p in (a, b, c, leftover)}
        keep = os.path.join(self.dir, "originals")
        rc, out = self.run_tool("--dry-run", "--keep-originals", keep, self.dir)
        self.assertEqual(rc, 0, out)
        self.assertIn("would convert " + os.path.join("v", "a.mp4") +
                      " (mpeg4 1280x720 -> 960x540)", out)
        self.assertIn("would delete the unfinished", out)
        self.assertIn("to convert: 2", out)
        self.assertIn("dry run: nothing was changed", out)
        self.assertEqual({p: (sha(p), os.stat(p).st_mtime_ns) for p in before}, before)
        self.assertFalse(os.path.exists(keep))

    def test_keep_originals(self):
        a = self.clip("media", "sub", "a.mp4")
        original = sha(a)
        keep = os.path.join(self.dir, "media", "originals")  # inside the input: not walked
        rc, out = self.run_tool("--keep-originals", keep, os.path.join(self.dir, "media"))
        self.assertEqual(rc, 0, out)
        kept = os.path.join(keep, "media", "sub", "a.mp4")
        self.assertEqual(sha(kept), original)
        self.assertEqual(self.streams(a)[0][0], "mpeg2video")
        self.assertIn("converted:  1", out)
        rc, out = self.run_tool("--keep-originals", keep, os.path.join(self.dir, "media"))
        self.assertIn("already MPEG-2: 1", out)
        self.assertEqual(sha(kept), original)

    # --- the temporary file, the replace and the recovery ---------------------

    def test_recovery_rules(self):
        # 1. the original removed, the verified file not renamed yet
        good = self.clip("v", "one.mp4.mstmp", vcodec="mpeg2video", fmt="mp4")
        # 2. an unfinished temporary file next to the unconverted original
        two = self.clip("v", "two.mp4")
        two_hash = sha(two)
        self.touch("v", "two.mp4.mstmp", data=b"\x00\x00\x00\x18ftypmp42 cut short")
        # 3. a temporary file next to a converted original (FAT32's cut rename)
        three = self.clip("v", "three.mp4", vcodec="mpeg2video")
        self.clip("v", "three.mp4.mstmp", vcodec="mpeg2video", fmt="mp4")
        # 4. the only copy, not a complete video
        self.touch("v", "four.mp4.mstmp", data=b"garbage")
        rc, out = self.run_tool("--dry-run", self.dir)
        self.assertIn("would rename", out)
        self.assertTrue(os.path.exists(good))
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 1, out)  # 3. and 4. need the user's look
        one = self.path("v", "one.mp4")
        self.assertFalse(os.path.exists(good))
        self.assertEqual(self.streams(one)[0][0], "mpeg2video")
        self.assertIn("finished the interrupted replace", out)
        self.assertIn("deleted the unfinished", out)
        self.assertFalse(os.path.exists(two + ".mstmp"))
        self.assertNotEqual(sha(two), two_hash)  # then converted
        self.assertEqual(self.streams(two)[0][0], "mpeg2video")
        self.assertTrue(os.path.exists(three + ".mstmp"))
        self.assertIn("FAT32", out)
        self.assertTrue(os.path.exists(self.path("v", "four.mp4.mstmp")))
        self.assertFalse(os.path.exists(self.path("v", "four.mp4")))
        self.assertIn("is not a complete video", out)

    def test_cut_between_removal_and_rename(self):
        """The process dies after the original is removed: the next run
        renames the verified temporary file."""
        a = self.clip("v", "a.mp4")

        class Crash(BaseException):
            pass

        with mock.patch.object(cv, "_rename", side_effect=Crash()), \
                self.assertRaises(Crash):
            self.run_tool("--jobs", "1", self.dir)
        self.assertFalse(os.path.exists(a))
        self.assertTrue(os.path.exists(a + ".mstmp"))
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 0, out)
        self.assertIn("finished the interrupted replace", out)
        self.assertEqual(self.streams(a)[0][0], "mpeg2video")
        self.assertFalse(os.path.exists(a + ".mstmp"))

    def test_replace_fails_keeps_the_original(self):
        a = self.clip("v", "a.mp4")
        original = sha(a)
        with mock.patch.object(cv, "_remove", side_effect=PermissionError("locked")):
            rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 1, out)
        self.assertIn("cannot replace the original", out)
        self.assertEqual(sha(a), original)
        # silent_remove goes through _remove too: the temporary file of a
        # locked original stays until the next run deletes it
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 0, out)
        self.assertEqual(self.streams(a)[0][0], "mpeg2video")

    def test_verification_failure_keeps_the_original(self):
        a = self.clip("v", "a.mp4")
        original = sha(a)
        with mock.patch.object(cv, "DURATION_TOLERANCE", -1.0):
            rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 1, out)
        self.assertIn("verification failed: duration", out)
        self.assertEqual(sha(a), original)
        self.assertFalse(os.path.exists(a + ".mstmp"))

    def _spawn(self, *args):
        return subprocess.Popen([sys.executable, SCRIPT] + list(args), stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, start_new_session=True)

    def _wait_for(self, path, proc, timeout=60):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if os.path.exists(path) and os.path.getsize(path) > 0:
                return True
            if proc.poll() is not None:
                return False
            time.sleep(0.005)
        return False

    @unittest.skipIf(os.name == "nt", "process groups and signals")
    def test_killed_during_the_encode(self):
        """A hard stop (power cut, kill -9) while ffmpeg writes: the
        original is untouched and the next run deletes the partial file."""
        a = self.clip("v", "long.mp4", size="640x360", seconds=10, extra=("-q:v", "10"))
        original = sha(a)
        proc = self._spawn("--jobs", "1", self.dir)
        try:
            self.assertTrue(self._wait_for(a + ".mstmp", proc), "the encode ended too soon")
        finally:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.communicate()
        self.assertEqual(sha(a), original)
        self.assertTrue(os.path.exists(a + ".mstmp"))
        rc, out = self.run_tool(self.dir)
        self.assertEqual(rc, 0, out)
        self.assertIn("deleted the unfinished", out)
        self.assertEqual(self.streams(a)[0][0], "mpeg2video")

    @unittest.skipIf(os.name == "nt", "process groups and signals")
    def test_ctrl_c_cleans_up(self):
        a = self.clip("v", "long.mp4", size="640x360", seconds=10, extra=("-q:v", "10"))
        original = sha(a)
        proc = self._spawn("--jobs", "1", self.dir)
        try:
            self.assertTrue(self._wait_for(a + ".mstmp", proc), "the encode ended too soon")
        finally:
            os.killpg(proc.pid, signal.SIGINT)  # Ctrl+C reaches the whole group
            out, _ = proc.communicate(timeout=60)
        self.assertEqual(proc.returncode, 130, out)
        self.assertEqual(sha(a), original)
        self.assertFalse(os.path.exists(a + ".mstmp"))
        self.assertIn(b"interrupted", out)


if __name__ == "__main__":
    unittest.main()
