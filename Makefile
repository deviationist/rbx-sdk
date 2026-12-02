.PHONY: check test test-scripts fmt \
        golden-corpus golden-baseline golden-compare golden-reference golden-agree \
        mirror-sync canary bump

GOLDEN = cargo run --locked -q -p rbx-golden
GOLDEN_REF = cargo run --locked -q -p rbx-golden --features reference

# The merge gate. There is no CI: the builder runs this and puts the result
# in the PR; the reviewer reruns it.
check:
	cargo fmt --check
	cargo clippy --locked -p rbx-sdk -p rbx-golden -- -D warnings
	cargo test --locked -p rbx-sdk -p rbx-golden
	$(MAKE) test-scripts

test:
	cargo test --locked -p rbx-sdk -p rbx-golden

# Filled in by the upstream-tracking slice; empty until scripts/tests/run.sh exists.
test-scripts:
	@if [ -x scripts/tests/run.sh ]; then scripts/tests/run.sh; else echo "test-scripts: no script tests yet"; fi

fmt:
	cargo fmt

golden-corpus:
	$(GOLDEN) -- corpus

golden-baseline:
	$(GOLDEN) -- baseline

golden-compare:
	$(GOLDEN) -- compare

golden-reference:
	$(GOLDEN_REF) -- reference

golden-agree:
	$(GOLDEN) -- agree

mirror-sync:
	scripts/mirror-sync.sh

canary:
	scripts/canary.sh

# make bump TAG=v1.12.0
bump:
	@test -n "$(TAG)" || { echo "usage: make bump TAG=<upstream-tag>"; exit 2; }
	scripts/bump-upstream.sh $(TAG)
