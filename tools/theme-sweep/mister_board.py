#!/usr/bin/env python3
"""Board side of the theme sweep's MiSTer pass (theme_sweep.py with
SWEEP_MISTER set): runs on the MiSTer (Python 3.9, standard library only),
copied next to the sweep's files by `theme_sweep.py mister-push`.

  mister_board.py keyd DIR      # a uinput keyboard reading DIR/keys (FIFO)
  mister_board.py key DIR NAME [SECONDS]
                                # sends NAME to keyd (held SECONDS, 0.1 by
                                # default) and appends "t_us key:NAME" to
                                # DIR/marks once it is released
  mister_board.py mark DIR NAME # appends "t_us NAME" to DIR/marks
  mister_board.py shot          # the visible framebuffer on stdout: the
                                # MiSTer_fb mode and the red and blue
                                # offsets on a line, then w*h*4 bytes
  mister_board.py idle PID MIN MAX [CPU%]
                                # waits until PID used less than CPU% (15)
                                # of one core over a second, at least MIN
                                # and at most MAX seconds; prints the wait
  mister_board.py cpu PID SECONDS
                                # PID's CPU time (utime + stime, every
                                # thread) over SECONDS, in % of one core
  mister_board.py desc          # the menu core's compositor descriptor and
                                # status block (read only, /dev/mem) as JSON

`keyd` creates a keyboard ("Sweep keyboard") once, before MiSTerStation
starts, so the program sees it as any keyboard at start-up. Main_MiSTer
sees it too: the sweep never sends the keys Main acts on while the
framebuffer is shown (F1 changes and saves the menu background, F7, F9 to
F12), see docs/MISTER.md ("Input").

`shot` reads /dev/fb0 at the size of /sys/module/MiSTer_fb/parameters/mode
("<format> <rb> <width> <height> <stride>") from the visible area's
`yoffset`, with the pixel layout of FBIOGET_VSCREENINFO (MiSTer_fb's
`8888 1` mode reports red at bit 16: bytes B, G, R, A).
"""
import fcntl
import os
import struct
import sys
import time

UI_SET_EVBIT = 0x40045564
UI_SET_KEYBIT = 0x40045565
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502
EV_SYN, EV_KEY = 0, 1

# X keysym names (the sweep's key names) -> Linux key codes
KEYS = {
    "Return": 28, "BackSpace": 14, "Escape": 1, "space": 57, "Tab": 15,
    "Up": 103, "Down": 108, "Left": 105, "Right": 106,
    "Page_Up": 104, "Page_Down": 109, "Home": 102, "End": 107,
    "bracketleft": 26, "bracketright": 27,
    "F2": 60, "F3": 61, "F4": 62, "F5": 63, "F6": 64, "F8": 66,
}
# Keys Main_MiSTer acts on while the framebuffer is shown on the menu core
# (menu.cpp): F1 changes and saves the menu background, F7 opens the
# joystick mapping, F9 toggles the framebuffer, F10 to F12 the light gun,
# Bluetooth pairing and the OSD.
FORBIDDEN = {"F1", "F7", "F9", "F10", "F11", "F12"}

FB_MODE = "/sys/module/MiSTer_fb/parameters/mode"


def now_us():
    return int(time.time() * 1_000_000)


def mark(d, name):
    with open(os.path.join(d, "marks"), "a") as f:
        f.write(f"{now_us()}\t{name}\n")


class Keyboard:
    def __init__(self):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        fcntl.ioctl(self.fd, UI_SET_EVBIT, EV_KEY)
        fcntl.ioctl(self.fd, UI_SET_EVBIT, EV_SYN)
        for code in range(1, 128):
            fcntl.ioctl(self.fd, UI_SET_KEYBIT, code)
        # uinput_user_dev: name, BUS_VIRTUAL, vendor, product, version,
        # ff_effects_max, then the four absolute axis arrays
        dev = struct.pack("80sHHHHI", b"Sweep keyboard", 6, 0x1209, 0x0002, 1, 0)
        os.write(self.fd, dev + b"\0" * (4 * 64 * 4))
        fcntl.ioctl(self.fd, UI_DEV_CREATE)

    def _key(self, code, value):
        t = time.time()
        for kind, c, v in ((EV_KEY, code, value), (EV_SYN, 0, 0)):
            os.write(self.fd, struct.pack("llHHi", int(t), int(t % 1 * 1e6), kind, c, v))

    def tap(self, code, hold):
        self._key(code, 1)
        time.sleep(hold)
        self._key(code, 0)

    def close(self):
        fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        os.close(self.fd)


def keyd(d):
    fifo = os.path.join(d, "keys")
    if not os.path.exists(fifo):
        os.mkfifo(fifo)
    kb = Keyboard()
    with open(os.path.join(d, "keyd.pid"), "w") as f:
        f.write(str(os.getpid()))
    try:
        while True:
            with open(fifo) as f:
                for line in f:
                    words = line.split()
                    if not words:
                        continue
                    if words[0] == "quit":
                        return
                    name = words[0]
                    hold = float(words[1]) if len(words) > 1 else 0.1
                    if name in KEYS and name not in FORBIDDEN:
                        kb.tap(KEYS[name], hold)
                        mark(d, f"key:{name}")
                    else:
                        mark(d, f"refused:{name}")
    finally:
        kb.close()


def key(d, name, hold):
    if name in FORBIDDEN or name not in KEYS:
        sys.exit(f"key {name} not sent")
    before = marks_count(d)
    with open(os.path.join(d, "keys"), "w") as f:
        f.write(f"{name} {hold}\n")
    deadline = time.time() + hold + 5
    while marks_count(d) == before and time.time() < deadline:
        time.sleep(0.02)


def marks_count(d):
    try:
        with open(os.path.join(d, "marks")) as f:
            return sum(1 for _ in f)
    except OSError:
        return 0


FBIOGET_VSCREENINFO = 0x4600


def shot():
    with open(FB_MODE) as f:
        mode = f.read().strip()
    _, _, w, h, stride = (int(x) for x in mode.split())
    with open("/dev/fb0", "rb") as fb:
        # fb_var_screeninfo: 8 words (sizes, offsets, bpp, grayscale), then
        # the red, green, blue and transp bitfields (offset, length, msb_right)
        var = struct.unpack("8I12I", fcntl.ioctl(fb, FBIOGET_VSCREENINFO, bytes(80)))
        yoffset, red, blue = var[5], var[8], var[14]
        fb.seek(yoffset * stride)
        data = fb.read(stride * h)
    out = sys.stdout.buffer
    # the mode, then the red and blue offsets of a pixel's 32-bit word
    out.write(f"{mode} {red} {blue}\n".encode())
    row = w * 4
    if stride == row:
        out.write(data)
    else:
        for y in range(h):
            out.write(data[y * stride:y * stride + row])
    out.flush()


def cpu_ticks(pid):
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def idle(pid, lo, hi, limit=15.0):
    hz = os.sysconf("SC_CLK_TCK")
    start = time.time()
    time.sleep(lo)
    try:
        while time.time() - start < hi:
            a = cpu_ticks(pid)
            time.sleep(1.0)
            if (cpu_ticks(pid) - a) * 100.0 / hz < limit:
                break
    except OSError:
        pass
    print(f"{time.time() - start:.1f}")


def cpu(pid, seconds):
    hz = os.sysconf("SC_CLK_TCK")
    a, t = cpu_ticks(pid), time.time()
    time.sleep(seconds)
    b, u = cpu_ticks(pid), time.time()
    print(f"{(b - a) * 100.0 / hz / (u - t):.1f}")


# MiSTerStation's menu core (misterstation-menu, docs/compositor-abi.md):
# the descriptor table at DESC_ADDR, the status block 0x100 after it
DESC_ADDR = 0x21800000


def desc():
    """The descriptor and the status block, mapped read only."""
    import json
    import mmap
    fd = os.open("/dev/mem", os.O_RDONLY | os.O_SYNC)
    try:
        m = mmap.mmap(fd, 4096, mmap.MAP_SHARED, mmap.PROT_READ, offset=DESC_ADDR)
    finally:
        os.close(fd)
    # word by word (uncached device memory)
    w = [struct.unpack("<I", m[i:i + 4])[0] for i in range(0, 0x128, 4)]
    m.close()

    def xy(v):
        return [v & 0xFFFF, v >> 16]

    ui, vid = w[0x20 // 4:0x60 // 4], w[0xA0 // 4:0xE0 // 4]
    out = {
        "desc": {"magic": f"{w[0]:08x}", "version": f"{w[1]:08x}", "seq": w[2],
                 "flags": w[3], "lfb_guard": xy(w[5]),
                 "ui": {"ctrl": f"{ui[0]:08x}", "en": ui[0] & 1, "follow": ui[0] >> 1 & 1,
                        "fmt": ui[0] >> 4 & 7, "opacity": ui[0] >> 16 & 255,
                        "dst_pos": xy(ui[4]), "dst_size": xy(ui[5])},
                 "video": {"ctrl": f"{vid[0]:08x}", "en": vid[0] & 1, "fmt": vid[0] >> 4 & 7,
                           "opacity": vid[0] >> 16 & 255, "base_y": f"{vid[1]:08x}",
                           "src": xy(vid[5]), "dst_pos": xy(vid[6]), "dst_size": xy(vid[7]),
                           "step": [vid[8], vid[9]]},
                 "bg": {"ctrl": f"{w[0x60 // 4]:08x}"}},
        "status": {"magic": f"{w[0x40]:08x}", "version": f"{w[0x41]:08x}", "frame": w[0x42],
                   "applied_seq": w[0x43], "state": f"{w[0x44]:02x}", "underruns": w[0x45],
                   "out": xy(w[0x46]), "lfb": xy(w[0x47]), "checksum": f"{w[0x48]:08x}"},
    }
    print(json.dumps(out))


def main():
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "keyd":
        keyd(args[0])
    elif cmd == "key":
        key(args[0], args[1], float(args[2]) if len(args) > 2 else 0.1)
    elif cmd == "mark":
        mark(args[0], args[1])
    elif cmd == "shot":
        shot()
    elif cmd == "idle":
        idle(int(args[0]), float(args[1]), float(args[2]),
             float(args[3]) if len(args) > 3 else 15.0)
    elif cmd == "cpu":
        cpu(int(args[0]), float(args[1]))
    elif cmd == "desc":
        desc()
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
