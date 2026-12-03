#!/usr/bin/env bash
# Fails when the default build of rbx-sdk pulls in the rekordbox feature's
# crates (SQLCipher through rbl-db, the library index, lofty).
# FEATURES=<list> is passed to `cargo tree --features`: the negative case
# (FEATURES=rekordbox must fail naming rbl-db).
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

args=(tree --locked -p rbx-sdk --no-default-features -e normal --prefix none)
if [ -n "${FEATURES:-}" ]; then
    args+=(--features "$FEATURES")
fi

tree=$(cargo "${args[@]}")
status=0
for crate in rbl-db rbl-index rusqlite lofty; do
    if grep -qE "^${crate} v" <<<"$tree"; then
        echo "check-default-tree: the default build of rbx-sdk contains ${crate}" >&2
        status=1
    fi
done
if [ "$status" -eq 0 ]; then
    echo "check-default-tree: ok (no rbl-db, rbl-index, rusqlite or lofty in the default tree)"
fi
exit "$status"
