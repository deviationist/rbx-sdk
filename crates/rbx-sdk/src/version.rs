//! Versions that go into every result.

/// This SDK's version.
pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The upstream release the `rbl-*` crates are pinned to: a tag, or a commit
/// sha for the canary's `rev` builds. Must equal the pin in the workspace
/// `Cargo.toml` (the `pins` test checks it).
pub const UPSTREAM_TAG: &str = "v1.11.0";

/// The JSON schema version. See `docs/json-shape.md` for when it changes.
pub const SCHEMA_VERSION: u32 = 1;
