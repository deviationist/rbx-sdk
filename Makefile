export GIT_TERMINAL_PROMPT=0

.PHONY: check test test-usb test-scripts public-check fmt helper \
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
	cargo clippy --locked --all-targets -p rbx-sdk -p rbx-golden --features rbx-sdk/rekordbox,rbx-sdk/test-support -- -D warnings
	cargo clippy --locked --all-targets -p rbx-analyze -- -D warnings
	cargo clippy --locked --all-targets -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write -- -D warnings
	cargo clippy --locked --all-targets -p rbx-addtrack -- -D warnings
	scripts/check-write-api.sh
	scripts/check-default-tree.sh
	scripts/check-write-surface.py
	cargo test --locked -p rbx-sdk --no-default-features
	RBXPORT_TEST=1 cargo test --locked -p rbx-sdk -p rbx-golden --features rbx-sdk/rekordbox
	cargo test --locked -p rbx-analyze
	RBXPORT_TEST=1 cargo test --locked -p rbx-sdk --features rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write --lib --test write_access --test write_access_no_events --test schema_tags --test key_tag \
		--test edit_add --test edit_add_no_events --test edit_names --test edit_upstream_pins --test schema_edit \
		--test edit_track --test edit_track_no_events --test edit_artwork --test edit_artwork_no_events --test edit_delete --test edit_delete_no_events \
		--test edit_my_tags --test edit_my_tags_no_events --test edit_reload --test edit_reload_no_events --test edit_playlist --test edit_playlist_no_events \
		--test library_share_check --test library_artwork \
		--test library_cues --test edit_cue --test edit_cue_no_events \
		--test write_checks --test write_checks_apps
	$(MAKE) test-usb
	RBXPORT_TEST=1 cargo test --locked -p rbx-addtrack
	$(MAKE) test-scripts
	$(MAKE) public-check

# The USB export tests (the SDK's export_to_folder among them, so with
# `write`) run upstream's export, which copies the DJ's
# settings from this machine's rekordbox settings folder: HOME and
# XDG_CONFIG_HOME point at a new empty folder (removed after), so there is
# none. Cargo's and rustup's own homes stay where they are. The test
# binaries are built first, with the environment as it is: built with the
# empty HOME, a compile wrapper that keeps state under HOME would write into
# the empty folder, and the tests that check it is empty would fail. The
# USB tests run only with RBX_SDK_USB_TESTS=1, which only this target sets:
# the other test lines skip them, so they never run with the real HOME.
USB_FEATURES = rbx-sdk/rekordbox,rbx-sdk/test-support,rbx-sdk/write
USB_TESTS = --test usb_selection --test usb_preview --test usb_preview_no_events --test schema_usb \
	--test usb_export --test usb_export_refusals --test usb_export_no_events --test usb_upstream_pins \
	--test usb_reads --test usb_reads_no_events

test-usb:
	cargo test --locked -p rbx-sdk --features $(USB_FEATURES) $(USB_TESTS) --no-run
	@empty="$$(mktemp -d)" && [ -d "$$empty" ] || exit 1; \
	CARGO_HOME="$${CARGO_HOME:-$$HOME/.cargo}" RUSTUP_HOME="$${RUSTUP_HOME:-$$HOME/.rustup}" \
	HOME="$$empty" XDG_CONFIG_HOME="$$empty/.config" RBXPORT_TEST=1 RBX_SDK_USB_TESTS=1 \
	cargo test --locked -p rbx-sdk --features $(USB_FEATURES) $(USB_TESTS); \
	status=$$?; rmdir "$$empty"; exit $$status

test:
	cargo test --locked -p rbx-sdk --no-default-features
	RBXPORT_TEST=1 cargo test --locked -p rbx-sdk -p rbx-golden --features rbx-sdk/rekordbox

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
	scripts/release.sh --tag $(VERSION)

# make bump-consumers TAG=v0.5.0 [ARGS="--dry-run"]
bump-consumers:
	@test -n "$(TAG)" || { echo "usage: make bump-consumers TAG=<tag> [ARGS=\"--dry-run\"]"; exit 2; }
	scripts/bump-consumers.sh $(TAG) $(ARGS)
