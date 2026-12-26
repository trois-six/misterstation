#!/usr/bin/env python3
"""Runs a test binary under qemu-user and gets it past qemu's fork deadlock.

    scripts/run-emulated-tests.py TEST_BINARY [libtest arguments]

A process that qemu-user emulates can fork while another of its threads
holds one of qemu's own locks: the child then waits forever for that lock,
before it runs a single instruction of the program it starts, and the test
that started it never ends. It happens at random, with qemu 8.2 and 11.1
alike, to the tests that start many processes from several threads.

When the binary prints nothing for QUIET seconds, it is killed and only
the tests that had not finished run again, at most RESTARTS times. A test
that fails is never run again, and a deadlock of the tested code comes back
at each run: both fail the script.
"""

import os
import re
import selectors
import signal
import subprocess
import sys

QUIET = float(os.environ.get("EMULATED_TESTS_QUIET", "300"))
RESTARTS = 4
DONE = re.compile(rb"^test (.+?)(?: - should panic.*?)? \.\.\. (ok|FAILED|ignored)")


def run(command, results):
    """The exit status, or None when killed after QUIET seconds without output."""
    p = subprocess.Popen(command, stdout=subprocess.PIPE, start_new_session=True)
    line = b""
    try:
        with selectors.DefaultSelector() as ready:
            ready.register(p.stdout, selectors.EVENT_READ)
            while ready.select(QUIET):
                data = os.read(p.stdout.fileno(), 65536)
                if not data:
                    return p.wait()
                sys.stdout.buffer.write(data)
                sys.stdout.buffer.flush()
                *lines, line = (line + data).split(b"\n")
                for text in lines:
                    if m := DONE.match(text):
                        results[m.group(1).decode()] = m.group(2).decode()
        # (a process left behind by a test may keep the output open)
        return p.poll()
    finally:
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        p.wait()


def main():
    binary, args = sys.argv[1], sys.argv[2:]
    listed = subprocess.run([binary, "--list", *args], stdout=subprocess.PIPE, text=True, check=True).stdout
    tests = [line.removesuffix(": test") for line in listed.splitlines() if line.endswith(": test")]
    results = {}
    command = [binary, *args]
    for _ in range(RESTARTS + 1):
        status = run(command, results)
        if status is not None:
            # (the failures of the runs that were killed count too)
            return 1 if status or "FAILED" in results.values() else 0
        left = [t for t in tests if t not in results]
        print(f"\n{sys.argv[0]}: nothing for {QUIET:.0f} s, {len(left)} tests not finished: {' '.join(left[:20])}",
              file=sys.stderr, flush=True)
        if not left:
            break
        command = [binary, "--exact", *left]
    print(f"{sys.argv[0]}: stuck", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
