#!/bin/sh
# Dead code probe: lists the items no shipping build uses.
#
# As a library, the crate exports its `pub` items, so rustc's dead_code
# lint stays silent about them. The probe copies the crate into
# target/dead-code-probe/crate, turns the copy into a binary only
# (`src/lib.rs` becomes the root of `src/main.rs`), and runs
# `cargo check --bin misterstation` on it for the four shipping builds and
# the `cfg(test)` build. The working tree is never modified; the copy is
# removed on exit, interrupted or not (the build cache stays in
# target/dead-code-probe/target).
#
# Output: one line per item reported dead in all four shipping builds,
# `file:line kind name`, tagged `[tests]` when the unit tests use it (live
# in the `cfg(test)` build), and `[feature]` when an optional feature uses
# it (with `--optional`, which adds a build with every optional feature,
# and its `cfg(test)` build).
# Items used by the integration tests (`tests/*.rs`) or the doctests are
# still listed: check their names there before removing anything.
#
# Usage: scripts/dead-code-probe.sh [--optional]
set -eu
cd "$(dirname "$0")/.."
optional=
case "${1:-}" in
'') ;;
--optional) optional=1 ;;
*)
  echo "usage: $0 [--optional]" >&2
  exit 2
  ;;
esac

probe=$(pwd)/target/dead-code-probe
copy=$probe/crate
trap 'rm -rf "$copy"' EXIT
trap 'exit 130' INT HUP TERM

mkdir -p "$probe/out"
rm -f "$probe"/out/*.json
# Same modification times as the tree: cargo's cache stays valid between
# runs.
rsync -a --delete --exclude /target --exclude /.git --exclude /.claude ./ "$copy/"
{
  sed 's/^pub mod /mod /' src/lib.rs
  printf '\nfn main() {\n    std::process::exit(crate::app::es_main::main());\n}\n'
} >"$copy/src/main.rs"
rm "$copy/src/lib.rs"

check() {
  name=$1
  shift
  echo "$0: cargo check $*" >&2
  (cd "$copy" && CARGO_TARGET_DIR="$probe/target" \
    cargo check -q --bin misterstation --message-format=json "$@") >"$probe/out/$name.json" ||
    {
      echo "$0: the $name build failed" >&2
      exit 1
    }
}
check default
check none --no-default-features
check armv7 --no-default-features --features mister-linux-update,music,ffmpeg,sinden
check aarch64 --no-default-features --features gles,music,ffmpeg
check test --profile test
if [ -n "$optional" ]; then
  features=sdl,gl,vulkan,gl14,gles1,cec,vlc,omxplayer,ffmpeg,pdf,mister-linux-update,music,perf-stats
  check optional --no-default-features --features "$features"
  # the unit tests of the optional features
  check test-optional --profile test --no-default-features --features "$features"
fi

python3 -I - "$probe/out" <<'EOF'
import json, os, re, sys

out = sys.argv[1]

def dead(name):
    path = os.path.join(out, name + ".json")
    if not os.path.exists(path):
        return None
    items = {}
    with open(path) as f:
        for line in f:
            try:
                m = json.loads(line)
            except ValueError:
                continue
            if m.get("reason") != "compiler-message":
                continue
            msg = m["message"]
            if (msg.get("code") or {}).get("code") not in ("dead_code", "unused_imports"):
                continue
            # "function `f` is never used", "fields `a` and `b` are never
            # read", "multiple associated items are never used"...
            kind = re.sub(r"^multiple |`.*| are never.*|:.*", "", msg["message"]).strip()
            for span in msg["spans"]:
                if not span["is_primary"] or not span["text"]:
                    continue
                t = span["text"][0]
                ident = t["text"][t["highlight_start"] - 1 : t["highlight_end"] - 1]
                items[(span["file_name"], span["line_start"], ident)] = kind
    return items

def compiled(name):
    """The source files the build compiled (the crate's dep-info)."""
    with open(os.path.join(out, name + ".json")) as f:
        for line in f:
            try:
                m = json.loads(line)
            except ValueError:
                continue
            if m.get("reason") == "compiler-artifact" and m["target"]["name"] == "misterstation":
                rmeta = next(p for p in m["filenames"] if p.endswith(".rmeta"))
                with open(re.sub(r"lib(misterstation-[^/]*)\.rmeta$", r"\1.d", rmeta)) as d:
                    deps = d.readline().split(":", 1)[1]
                # paths relative to the crate root, as in the diagnostics
                root = os.path.dirname(m["manifest_path"]) + "/"
                return {p[len(root):] if p.startswith(root) else p for p in deps.split()}
    raise SystemExit(f"no artifact in the {name} build")


# An item is dead when every shipping build that compiles its file reports
# it dead: a module gated to one build (mister::system, the compositor's
# video path, the GL backends) counts in that build alone.
names = ("default", "none", "armv7", "aarch64")
shipping = [dead(n) for n in names]
files = [compiled(n) for n in names]
kinds = {}
for s in shipping:
    kinds.update(s)
common = {
    key
    for key in kinds
    if all(key in s for s, f in zip(shipping, files) if key[0] in f)
}
test = dead("test")
test_optional = dead("test-optional")
if test_optional is not None:
    # used by the unit tests of any build
    test = {k: v for k, v in test.items() if k in test_optional}
optional = dead("optional")
counts = {"dead": 0, "tests": 0, "feature": 0}
for key in sorted(common, key=lambda k: (k[0], k[1], k[2])):
    tags = []
    if optional is not None and key not in optional:
        tags.append("[feature]")
        counts["feature"] += 1
    if key not in test:
        tags.append("[tests]")
        counts["tests"] += 1
    if not tags:
        counts["dead"] += 1
    f, l, i = key
    print(f"{f}:{l} {kinds[key]} {i}" + ("" if not tags else " " + " ".join(tags)))
print(
    f"{len(common)} items dead in every shipping build compiling them: {counts['dead']} unused by the "
    f"unit tests{' and every optional feature' if optional is not None else ''}, "
    f"{counts['tests']} used by the unit tests"
    + (f", {counts['feature']} used by an optional feature" if optional is not None else ""),
    file=sys.stderr,
)
EOF
