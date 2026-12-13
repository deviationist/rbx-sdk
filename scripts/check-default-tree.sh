#!/usr/bin/env bash
# Fails when the default build of rbx-sdk pulls in the rekordbox feature's
# crates (SQLCipher through rbl-db, the library index, lofty, the write
# checks' process list sysinfo, the artwork image check's decoder image,
# the USB export's crates rbl-export, rbl-pdb, rbl-onelibrary, rbl-devices
# and blake3 under them).
# FEATURES=<list> is passed to `cargo tree --features`: the negative case
# (FEATURES=rekordbox must fail naming rbl-db).
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

args=(tree --locked -p rbx-sdk --no-default-features -e normal --prefix none)
if [ -n "${FEATURES:-}" ]; then
    args+=(--features "$FEATURES")
fi

# The helper (rbx-analyze) takes the SDK's default features, so its tree is
# held to the same rule as the SDK's own.
trees=("$(cargo "${args[@]}")" "$(cargo tree --locked -p rbx-analyze -e normal --prefix none)")
status=0
for tree in "${trees[@]}"; do
    grep -qE '^rbx-sdk v' <<<"$tree" || { echo "check-default-tree: cargo tree output has no rbx-sdk node" >&2; status=1; }
done
labels=(rbx-sdk rbx-analyze)
for i in 0 1; do
    for crate in rbl-db rbl-index rusqlite lofty sysinfo image \
        rbl-export rbl-pdb rbl-onelibrary rbl-devices blake3; do
        if grep -qE "^${crate} v" <<<"${trees[$i]}"; then
            echo "check-default-tree: the default build of ${labels[$i]} contains ${crate}" >&2
            status=1
        fi
    done
done
if [ "$status" -eq 0 ]; then
    echo "check-default-tree: ok (no rbl-db, rbl-index, rusqlite, lofty, sysinfo, image, rbl-export, rbl-pdb, rbl-onelibrary, rbl-devices or blake3 in the default tree of rbx-sdk or rbx-analyze)"
fi
exit "$status"
