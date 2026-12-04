export GIT_TERMINAL_PROMPT=0

.PHONY: check test test-scripts public-check fmt tag-probe helper \
        golden-corpus golden-baseline golden-compare golden-reference golden-agree \
        mirror-sync canary bump release-tag bump-consumers

# Extra flags for rbx-golden: make golden-compare ARGS="--set rbxport"
ARGS ?=
GOLDEN = cargo run --locked -q -p rbx-golden
GOLDEN_REF = cargo run --locked -q -p rbx-golden --features reference

# The merge gate. No CI runs it (the helper workflow only builds the helper):
# the builder runs this and puts the result
# in the PR; the reviewer reruns it.
check:
	cargo fmt --check
	cargo clippy --locked -p rbx-sdk --no-default-features -- -D warnings
	cargo clippy --locked --all-targets -p rbx-sdk -p rbx-golden -p rbx-tagprobe --features rbx-sdk/rekordbox,rbx-sdk/test-support -- -D warnings
	cargo clippy --locked --all-targets -p rbx-analyze -- -D warnings
	cargo clippy --locked --all-targets -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write -- -D warnings
	scripts/check-write-api.sh
	scripts/check-default-tree.sh
	scripts/check-write-surface.py
	cargo test --locked -p rbx-sdk --no-default-features
	RBXPORT_TEST=1 cargo test --locked -p rbx-sdk -p rbx-golden -p rbx-tagprobe --features rbx-sdk/rekordbox
	cargo test --locked -p rbx-analyze
	RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --lib --test write_access --test write_access_no_events --test schema_tags
	$(MAKE) test-scripts
	$(MAKE) public-check

test:
	cargo test --locked -p rbx-sdk --no-default-features
	RBXPORT_TEST=1 cargo test --locked -p rbx-sdk -p rbx-golden -p rbx-tagprobe --features rbx-sdk/rekordbox

# The read-only tag probe (slice S0): make tag-probe ARGS="<folder> --out <report>"
tag-probe:
	cargo run --locked -q -p rbx-tagprobe -- $(ARGS)

# Build, verify and package the rbx-analyze helper: make helper ARGS="--target <triple> --out <dir>"
helper:
	scripts/build-helper.sh $(ARGS)

# Keep private-setup details out of the tracked files (offline, rules in the script).
public-check:
	python3 scripts/publish/public-check.py

# Filled in by the upstream-tracking slice; empty until scripts/tests/run.sh exists.
test-scripts:
	@if [ -x scripts/tests/run.sh ]; then scripts/tests/run.sh; else echo "test-scripts: no script tests yet"; fi

fmt:
	cargo fmt

golden-corpus:
	$(GOLDEN) -- corpus $(ARGS)

golden-baseline:
	$(GOLDEN) -- baseline $(ARGS)

golden-compare:
	$(GOLDEN) -- compare $(ARGS)

golden-reference:
	$(GOLDEN_REF) -- reference $(ARGS)

golden-agree:
	$(GOLDEN) -- agree $(ARGS)

mirror-sync:
	scripts/mirror-sync.sh

canary:
	scripts/canary.sh

# make bump TAG=v1.12.0
bump:
	@test -n "$(TAG)" || { echo "usage: make bump TAG=<upstream-tag>"; exit 2; }
	scripts/bump-upstream.sh $(TAG)

# Releases and consumers: docs/releasing.md.
# make release-tag VERSION=0.5.0
release-tag:
	@test -n "$(VERSION)" || { echo "usage: make release-tag VERSION=<x.y.z>"; exit 2; }
	@test -x scripts/release.sh || { echo "scripts/release.sh does not exist yet (slice R of docs/plans/consumer-bump.md)"; exit 2; }
	scripts/release.sh --tag $(VERSION)

# make bump-consumers TAG=v0.5.0 [ARGS="--dry-run"]
bump-consumers:
	@test -n "$(TAG)" || { echo "usage: make bump-consumers TAG=<tag> [ARGS=\"--dry-run\"]"; exit 2; }
	@test -x scripts/bump-consumers.sh || { echo "scripts/bump-consumers.sh does not exist yet (slice B of docs/plans/consumer-bump.md)"; exit 2; }
	scripts/bump-consumers.sh $(TAG) $(ARGS)
