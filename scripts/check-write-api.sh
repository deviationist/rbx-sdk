#!/usr/bin/env bash
# Proves two things about the write API of rbx-sdk:
#   1. Without the `write` feature it does not exist: the probe (which names
#      every write entry point) must FAIL to compile, with exactly the
#      expected errors (one E0432 per imported item, one E0425 per full-path
#      call) and no other error.
#   2. With `write` it compiles (the control: the probe is not blind).
# And exactly one workspace tool turns `write` on: the add-track dev tool
# (tools/rbx-addtrack), which must; every other tool must not, and a tool this
# script does not know fails it.
# PROBE_FEATURES=probe,write turns step 1 into the negative case: the check
# must then fail.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

features="${PROBE_FEATURES:-probe}"
expected_e0432=3   # write_tags, write_tags_files, add_track in the `use`
expected_e0425=3   # the three full-path calls
status=0

out=$(cargo check --locked -p write-api-probe --features "$features" --message-format short 2>&1) && built=1 || built=0
if [ "$built" -eq 1 ]; then
    echo "check-write-api: the probe compiled with features '$features': the write API exists without the write feature" >&2
    status=1
else
    n0432=$(grep -c 'error\[E0432\]' <<<"$out" || true)
    n0425=$(grep -c 'error\[E0425\]' <<<"$out" || true)
    total=$(grep -c '^[^ ]*: error' <<<"$out" || true)
    if [ "$n0432" -ne "$expected_e0432" ] || [ "$n0425" -ne "$expected_e0425" ] \
        || [ "$total" -ne $((expected_e0432 + expected_e0425)) ]; then
        echo "check-write-api: the probe failed for the wrong reason (want ${expected_e0432}x E0432 and ${expected_e0425}x E0425, nothing else; got E0432=${n0432} E0425=${n0425} errors=${total})" >&2
        echo "$out" >&2
        status=1
    else
        # The right items: each E0432 names one entry point, each E0425 a call.
        for name in write_tags write_tags_files add_track; do
            if ! grep -q "error\[E0432\]: unresolved import \`rbx_sdk::${name}\`" <<<"$out" \
                || ! grep -q "error\[E0425\]: cannot find function \`${name}\` in crate \`rbx_sdk\`" <<<"$out"; then
                echo "check-write-api: the probe's errors do not name ${name} as expected" >&2
                echo "$out" >&2
                status=1
            fi
        done
    fi
fi

if ! ctl=$(cargo check --locked -p write-api-probe --features probe,write --message-format short 2>&1); then
    echo "check-write-api: the probe does not compile with the write feature on (the control failed)" >&2
    echo "$ctl" >&2
    status=1
fi

known="rbx-addtrack rbx-analyze rbx-golden rbx-tagprobe write-api-probe"
for manifest in tools/*/Cargo.toml; do
    name=$(sed -nE 's/^name *= *"([^"]*)".*/\1/p' "$manifest" | head -n1)
    case " $known " in
        *" $name "*) ;;
        *)
            echo "check-write-api: tools/ has ${name:-$manifest}, which this check does not know: say whether it may turn write on" >&2
            status=1
            ;;
    esac
done

tree=$(cargo tree --locked -e features -p rbx-addtrack -i rbx-sdk)
if ! grep -q 'rbx-sdk feature "write"' <<<"$tree"; then
    echo "check-write-api: rbx-addtrack (the add-track dev tool) does not show rbx-sdk's write feature" >&2
    status=1
fi

for tool in rbx-analyze rbx-golden rbx-tagprobe; do
    tree=$(cargo tree --locked -e features -p "$tool" -i rbx-sdk)
    # Positive control: the output must show rbx-sdk's features at all, so a
    # change of cargo's output format fails here instead of passing the grep.
    # rbx-analyze takes the default features only, so for it the control is
    # the rbx-sdk node itself, and `rekordbox` must be absent too.
    if [ "$tool" = rbx-analyze ]; then
        tree=$(cargo tree --locked -e normal,features -p "$tool" -i rbx-sdk)
        if ! grep -q '^rbx-sdk v' <<<"$tree"; then
            echo "check-write-api: cargo tree for ${tool} does not show rbx-sdk as expected" >&2
            status=1
        fi
        if grep -q 'rbx-sdk feature "rekordbox"' <<<"$tree"; then
            echo "check-write-api: ${tool} turns the rekordbox feature on" >&2
            status=1
        fi
    elif ! grep -q 'rbx-sdk feature "rekordbox"' <<<"$tree"; then
        echo "check-write-api: cargo tree for ${tool} does not show rbx-sdk's features as expected" >&2
        status=1
    fi
    if grep -q 'rbx-sdk feature "write"' <<<"$tree"; then
        echo "check-write-api: ${tool} turns the write feature on" >&2
        status=1
    fi
done

if [ "$status" -eq 0 ]; then
    echo "check-write-api: ok (the probe fails without write with ${expected_e0432}x E0432 and ${expected_e0425}x E0425 only, compiles with it; write is on in rbx-addtrack only)"
fi
exit "$status"
