#!/usr/bin/env python3
"""A virtual gamepad for start-up checks, like a Batocera cabinet's
"GPIO Controller" pads: buttons held down from the moment the device
appears (GPIO inputs wired to nothing read "pressed"), the X axis
optionally off center, and optionally a button toggling at a given rate
(a noisy input). Start it before the program, which then opens it as a
joystick.

    tools/es-reference/uinput-pad.py SECONDS [BTN_START BTN_SOUTH ...]
                                     [--axis] [--noise HZ]

Needs python3-evdev and read-write access to /dev/uinput (the seat's ACL
or a udev rule); the device is visible to the whole system while it runs.
"""
import sys
import time

from evdev import AbsInfo, UInput, ecodes


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit(__doc__)
    seconds = float(args.pop(0))
    axis = "--axis" in args
    if axis:
        args.remove("--axis")
    noise = 0.0
    if "--noise" in args:
        i = args.index("--noise")
        noise = float(args[i + 1])
        del args[i:i + 2]
    held = [getattr(ecodes, name) for name in args]

    buttons = [ecodes.BTN_SOUTH, ecodes.BTN_EAST, ecodes.BTN_NORTH, ecodes.BTN_WEST,
               ecodes.BTN_TL, ecodes.BTN_TR, ecodes.BTN_SELECT, ecodes.BTN_START,
               ecodes.BTN_MODE, ecodes.BTN_THUMBL, ecodes.BTN_THUMBR]
    caps = {
        ecodes.EV_KEY: buttons,
        ecodes.EV_ABS: [(ecodes.ABS_X, AbsInfo(0, -1, 1, 0, 0, 0)),
                        (ecodes.ABS_Y, AbsInfo(0, -1, 1, 0, 0, 0))],
    }
    pad = UInput(caps, name="GPIO Controller 1", vendor=0x0001, product=0x0001,
                 version=0x0100, bustype=ecodes.BUS_USB)
    try:
        for button in held:
            pad.write(ecodes.EV_KEY, button, 1)
        if axis:
            pad.write(ecodes.EV_ABS, ecodes.ABS_X, -1)
        pad.syn()
        print(f"{pad.device.path}: held {args}, axis {axis}, noise {noise} Hz", flush=True)
        end = time.monotonic() + seconds
        state = 0
        while time.monotonic() < end:
            if noise > 0:
                state ^= 1
                pad.write(ecodes.EV_KEY, ecodes.BTN_THUMBR, state)
                pad.syn()
                time.sleep(1.0 / noise)
            else:
                time.sleep(0.1)
    finally:
        pad.close()


if __name__ == "__main__":
    main()
