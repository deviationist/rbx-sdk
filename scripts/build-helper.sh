#!/usr/bin/env bash
# Builds, verifies and packages the rbx-analyze helper. The one entry point:
# a person and CI run exactly this, with no judgement calls inside it.
#
#   scripts/build-helper.sh [--target <triple>] [--out <dir>]
#
# 1. builds the helper in release for the target (default: the host's). Besides
#    the host, one cross target is accepted: x86_64-apple-darwin on an Apple
#    Silicon Mac, whose binary the self-check runs under Rosetta 2. A Windows
#    (msvc) target needs RUSTFLAGS with +crt-static (no VC++ redistributable),
# 2. generates a click track at a known BPM (Python standard library, in a temp dir),
# 3. runs the BUILT binary on it and checks the BPM (tolerance below) and the
#    JSON shape, and that an undecodable file exits 1 with one stderr line,
# 4. writes <out>/rbx-analyze-<version>-<target>[.exe] and a .sha256 beside it.
# Any failure exits non-zero with one clear line. Touches only target/, the
# out dir and a temp dir (removed on exit); no audio or library of yours.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

EXPECTED_BPM=128
FIXTURE_SECS=24
TOLERANCE=1.0

die() { echo "build-helper: $*" >&2; exit 1; }
usage() { echo "usage: scripts/build-helper.sh [--target <triple>] [--out <dir>]" >&2; exit "${1:-2}"; }

target=""
out="dist"
while [ $# -gt 0 ]; do
    case "$1" in
        --target) [ $# -ge 2 ] || usage; target="$2"; shift 2 ;;
        --out) [ $# -ge 2 ] || usage; out="$2"; shift 2 ;;
        -h|--help) usage 0 ;;
        *) echo "build-helper: unknown argument '$1'" >&2; usage ;;
    esac
done

command -v cargo >/dev/null || die "cargo not found"
# python3 on Linux and macOS; python in a Windows runner's bash.
if python3 -c '' >/dev/null 2>&1; then
    py=python3
elif python -c '' >/dev/null 2>&1; then
    py=python
else
    die "python3 (or python) not found (needed to check the JSON)"
fi
if command -v sha256sum >/dev/null; then
    sha() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null; then
    sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    die "neither sha256sum nor shasum found"
fi

host=$(rustc -vV | sed -n 's/^host: //p')
[ -n "$host" ] || die "cannot read the host triple from rustc -vV"
# Tests only: pretend to be another host, to reach the foreign-target rules.
if [ "${RBX_TEST:-}" = 1 ] && [ -n "${BUILD_HELPER_HOST:-}" ]; then
    host=$BUILD_HELPER_HOST
fi
[ -n "$target" ] || target="$host"
# A Windows binary must not need the VC++ redistributable.
case "$target" in
    *windows-msvc*)
        case "${RUSTFLAGS:-}" in
            *+crt-static*) ;;
            *) die "a $target build needs the C runtime linked statically: set RUSTFLAGS='-C target-feature=+crt-static'" ;;
        esac ;;
esac
# How the built binary is run: directly, or (Intel Mac target on Apple Silicon)
# through Rosetta 2. A check that cannot run is a failure, never a skip.
run_prefix=""
if [ "$target" != "$host" ]; then
    if [ "$host" = "aarch64-apple-darwin" ] && [ "$target" = "x86_64-apple-darwin" ]; then
        arch -x86_64 /usr/bin/true >/dev/null 2>&1 \
            || die "Rosetta 2 is not installed, so the $target binary cannot be run to verify it (softwareupdate --install-rosetta --agree-to-license)"
        run_prefix="arch -x86_64"
    else
        die "target $target is not the host $host: the built binary could not be run to verify it (build it on a $target machine)"
    fi
fi
# shellcheck disable=SC2086  # run_prefix is a fixed, word-split command prefix
run() { $run_prefix "$@"; }

ext=""
case "$target" in *windows*) ext=".exe" ;; esac
target_dir="${CARGO_TARGET_DIR:-target}"

echo "build-helper: building rbx-analyze for $target"
cargo build --release --locked -p rbx-analyze --bin rbx-analyze --target "$target" \
    || die "cargo build of rbx-analyze failed"
bin="$target_dir/$target/release/rbx-analyze$ext"
[ -x "$bin" ] || die "built binary not found at $bin"

tmp=$(mktemp -d "${TMPDIR:-/tmp}/rbx-helper.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

version_line=$(run "$bin" --version) || die "'$bin --version' failed"
version=$(sed -n 's/^rbx-analyze \([^ ]*\) (rbx-sdk .*, upstream .*)$/\1/p' <<<"$version_line")
[ -n "$version" ] || die "unexpected --version output: $version_line"

# The click track: a decaying 60 Hz thump on every beat, mono 16-bit, 22.05 kHz.
"$py" -I - "$tmp/click.wav" "$EXPECTED_BPM" "$FIXTURE_SECS" <<'PY' || die "the fixture generator failed"
import math, struct, sys, wave
path, bpm, secs = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
rate = 22050
total = round(secs * rate)
samples = [0.0] * total
thump = int(0.08 * rate)
beat = 0
while True:
    start = round(beat * 60.0 / bpm * rate)
    if start >= total:
        break
    for i in range(min(thump, total - start)):
        t = i / rate
        samples[start + i] += 0.9 * math.exp(-t * 45.0) * math.sin(2 * math.pi * 60.0 * t)
    beat += 1
with wave.open(path, "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(rate)
    w.writeframes(b"".join(struct.pack("<h", max(-32768, min(32767, int(s * 32768)))) for s in samples))
PY
run "$bin" "$tmp/click.wav" >"$tmp/out.jsonl" 2>"$tmp/err.txt" || die "the helper failed on the click track: $(head -c 300 "$tmp/err.txt")"

"$py" -I - "$tmp/out.jsonl" "$tmp/click.wav" "$EXPECTED_BPM" "$TOLERANCE" <<'PY' || die "the JSON check failed (see above)"
import json, sys
path, wav, want, tol = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4])
lines = [l for l in open(path, encoding="utf-8").read().splitlines() if l]
if len(lines) != 1:
    sys.exit("want exactly 1 JSON line, got %d" % len(lines))
o = json.loads(lines[0])
def need(cond, msg):
    if not cond:
        sys.exit(msg)
need(o.get("status") == "analyzed", "status is %r, want 'analyzed'" % o.get("status"))
need(o.get("path") == wav, "path is %r, want %r" % (o.get("path"), wav))
need(isinstance(o.get("schema_version"), int), "schema_version missing")
need("key" not in o and "waveform" not in o, "default steps must be bpm only")
need(o.get("provenance", {}).get("preset") == "rekordbox", "preset is not rekordbox")
b = o.get("bpm", {})
need(b.get("status") == "ok", "bpm step is %r, want 'ok'" % b.get("status"))
for k in ("bpm", "bpm_x100", "confidence", "first_beat_ms", "segments"):
    need(k in b, "bpm.%s missing" % k)
got = float(b["bpm"])
need(abs(got - want) <= tol, "BPM %.3f is not within %.1f of %.1f" % (got, tol, want))
print("build-helper: JSON shape ok; BPM measured %.3f, expected %.1f (tolerance %.1f)" % (got, want, tol))
PY

# A file that cannot be decoded: exit 1, one reason line on stderr, a failed JSON line.
echo "not audio" >"$tmp/bad.wav"
rc=0
run "$bin" "$tmp/bad.wav" >"$tmp/bad.jsonl" 2>"$tmp/bad.err" || rc=$?
[ "$rc" -eq 1 ] || die "an undecodable file must exit 1, got $rc"
[ "$(wc -l <"$tmp/bad.err" | tr -d ' ')" -eq 1 ] || die "an undecodable file must give one stderr line: $(cat "$tmp/bad.err")"
grep -q '"status":"failed"' "$tmp/bad.jsonl" || die "an undecodable file must give a failed JSON line"

mkdir -p "$out"
name="rbx-analyze-$version-$target$ext"
cp "$bin" "$out/$name"
sum=$(sha "$out/$name")
printf '%s  %s\n' "$sum" "$name" >"$out/$name.sha256"

echo "build-helper: $version_line"
echo "build-helper: artifact $out/$name"
echo "build-helper: sha256   $sum"
echo "build-helper: ok"
