#!/usr/bin/env python3
"""A keyboard over SSH for a MiSTer that has no keyboard or pad plugged in.

Run it on the MiSTer from an interactive SSH session:

    scp scripts/mister-ssh-keyboard.py root@mister:/media/fat/misterstation/
    ssh -t root@mister python3 /media/fat/misterstation/mister-ssh-keyboard.py

It creates a virtual keyboard (uinput) and sends every key typed in the
terminal to it: arrows, Enter, Escape, Backspace, Tab, Space, letters,
digits, F1-F12, Home/End, Page Up/Down, Delete. Whoever owns the screen gets
the keys: MiSTerStation, or Main_MiSTer's menu and OSD when they are shown.

Ctrl-T holds the next key for 1.5 s (EmulationStation's "hold a button"
prompts). Ctrl-Q or Ctrl-C quits and removes the virtual keyboard.
"""
import fcntl
import os
import select
import struct
import sys
import termios
import time
import tty

UI_SET_EVBIT = 0x40045564
UI_SET_KEYBIT = 0x40045565
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502
EV_SYN, EV_KEY = 0, 1

KEY_ESC, KEY_ENTER, KEY_BACKSPACE, KEY_TAB, KEY_SPACE = 1, 28, 14, 15, 57
KEY_LEFTSHIFT = 42
NAMED = {
    "up": 103, "down": 108, "left": 105, "right": 106,
    "home": 102, "end": 107, "pageup": 104, "pagedown": 109,
    "insert": 110, "delete": 111,
    "f1": 59, "f2": 60, "f3": 61, "f4": 62, "f5": 63, "f6": 64,
    "f7": 65, "f8": 66, "f9": 67, "f10": 68, "f11": 87, "f12": 88,
}
# Terminal escape sequences (xterm and the Linux console).
SEQUENCES = {
    "[A": "up", "[B": "down", "[C": "right", "[D": "left",
    "OA": "up", "OB": "down", "OC": "right", "OD": "left",
    "[H": "home", "[F": "end", "OH": "home", "OF": "end",
    "[1~": "home", "[4~": "end", "[2~": "insert", "[3~": "delete",
    "[5~": "pageup", "[6~": "pagedown",
    "OP": "f1", "OQ": "f2", "OR": "f3", "OS": "f4",
    "[[A": "f1", "[[B": "f2", "[[C": "f3", "[[D": "f4", "[[E": "f5",
    "[11~": "f1", "[12~": "f2", "[13~": "f3", "[14~": "f4",
    "[15~": "f5", "[17~": "f6", "[18~": "f7", "[19~": "f8",
    "[20~": "f9", "[21~": "f10", "[23~": "f11", "[24~": "f12",
}
# US layout: character -> (key code, shift).
CHARS = {}
for i, ch in enumerate("1234567890"):
    CHARS[ch] = (2 + i, False)
for row, first in (("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)):
    for i, ch in enumerate(row):
        CHARS[ch] = (first + i, False)
        CHARS[ch.upper()] = (first + i, True)
for ch, code in (("-", 12), ("=", 13), ("[", 26), ("]", 27), (";", 39),
                 ("'", 40), ("`", 41), ("\\", 43), (",", 51), (".", 52),
                 ("/", 53)):
    CHARS[ch] = (code, False)
CHARS[" "] = (KEY_SPACE, False)


class Keyboard:
    def __init__(self):
        self.fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
        fcntl.ioctl(self.fd, UI_SET_EVBIT, EV_KEY)
        fcntl.ioctl(self.fd, UI_SET_EVBIT, EV_SYN)
        for code in range(1, 128):
            fcntl.ioctl(self.fd, UI_SET_KEYBIT, code)
        # uinput_user_dev: name, bustype (BUS_VIRTUAL), vendor, product,
        # version, ff_effects_max, then the four absolute axis arrays.
        dev = struct.pack("80sHHHHI", b"SSH keyboard", 6, 0x1209, 0x0001, 1, 0)
        os.write(self.fd, dev + b"\0" * (4 * 64 * 4))
        fcntl.ioctl(self.fd, UI_DEV_CREATE)

    def _event(self, kind, code, value):
        now = time.time()
        os.write(self.fd, struct.pack("llHHi", int(now), int(now % 1 * 1e6),
                                      kind, code, value))

    def _key(self, code, value):
        self._event(EV_KEY, code, value)
        self._event(EV_SYN, 0, 0)

    def tap(self, code, shift=False, hold=0.08):
        if shift:
            self._key(KEY_LEFTSHIFT, 1)
        self._key(code, 1)
        time.sleep(hold)
        self._key(code, 0)
        if shift:
            self._key(KEY_LEFTSHIFT, 0)

    def close(self):
        fcntl.ioctl(self.fd, UI_DEV_DESTROY)
        os.close(self.fd)


def read_key(stdin):
    """Returns (code, shift) for the next key typed, None for an unknown
    sequence, or "quit" / "hold"."""
    ch = os.read(stdin, 1).decode("latin-1")
    if ch in ("\x03", "\x11"):
        return "quit"
    if ch == "\x14":
        return "hold"
    if ch == "\x1b":
        # A terminal sends a whole sequence at once: take what follows
        # within 30 ms.
        seq = ""
        while select.select([stdin], [], [], 0.03)[0]:
            seq += os.read(stdin, 16).decode("latin-1")
        if not seq:
            return (KEY_ESC, False)
        name = SEQUENCES.get(seq)
        return (NAMED[name], False) if name else None
    if ch in ("\r", "\n"):
        return (KEY_ENTER, False)
    if ch == "\x7f":
        return (KEY_BACKSPACE, False)
    if ch == "\t":
        return (KEY_TAB, False)
    return CHARS.get(ch)


def main():
    if not sys.stdin.isatty():
        sys.exit("Run it from an interactive terminal: ssh -t ...")
    keyboard = Keyboard()
    stdin = sys.stdin.fileno()
    saved = termios.tcgetattr(stdin)
    print("SSH keyboard ready. Ctrl-T: hold the next key 1.5 s. "
          "Ctrl-Q or Ctrl-C: quit.\r")
    hold = False
    try:
        tty.setraw(stdin)
        while True:
            key = read_key(stdin)
            if key == "quit":
                break
            if key == "hold":
                hold = True
                sys.stdout.write("(hold) ")
                sys.stdout.flush()
                continue
            if key is None:
                continue
            keyboard.tap(*key, hold=1.5 if hold else 0.08)
            hold = False
    finally:
        termios.tcsetattr(stdin, termios.TCSADRAIN, saved)
        keyboard.close()
        print()


if __name__ == "__main__":
    main()
