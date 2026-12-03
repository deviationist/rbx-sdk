//! Pin checks: the version constant and the toolchain file agree with the
//! workspace pin.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Value of `key = "..."` on a manifest line.
fn quoted(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("{key} = \""))? + key.len() + 4;
    let rest = &line[start..];
    Some(rest[..rest.find('"')?].to_string())
}

/// Every `rbl-*` git dependency in the workspace manifest as (name, url,
/// tag-or-rev). A canary `rev` build rewrites the tag to a rev.
fn rbl_pins(manifest: &str) -> Vec<(String, String, String)> {
    let pins: Vec<_> = manifest
        .lines()
        .filter(|l| l.starts_with("rbl-") && l.contains("git ="))
        .map(|l| {
            let name = l.split([' ', '=']).next().unwrap().to_string();
            let url = quoted(l, "git").expect("git url");
            let rev = quoted(l, "tag")
                .or_else(|| quoted(l, "rev"))
                .expect("tag or rev");
            (name, url, rev)
        })
        .collect();
    assert!(!pins.is_empty(), "no rbl-* pins found");
    pins
}

fn channel(toolchain_toml: &str) -> String {
    let line = toolchain_toml
        .lines()
        .find(|l| l.trim_start().starts_with("channel"))
        .expect("channel line");
    line.split('"').nth(1).expect("quoted channel").to_string()
}

fn host_triple() -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let out = Command::new(rustc).arg("-vV").output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .expect("host line in rustc -vV")
        .to_string()
}

#[test]
fn upstream_tag_matches_the_workspace_pin() {
    let manifest = std::fs::read_to_string(workspace_root().join("Cargo.toml")).unwrap();
    let pins = rbl_pins(&manifest);
    let (_, url0, rev0) = &pins[0];
    for (name, url, rev) in &pins {
        assert_eq!(url, url0, "{name} uses a different git URL");
        assert_eq!(rev, rev0, "{name} uses a different tag or rev");
    }
    assert_eq!(rbx_sdk::UPSTREAM_TAG, rev0);
}

#[test]
fn toolchain_matches_upstreams_at_the_pin() {
    let root = workspace_root();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    // Restricted to the host platform so `--offline` needs only crates this
    // machine has already built (other targets' crates are not downloaded).
    let out = Command::new(cargo)
        .args(["metadata", "--offline", "--format-version", "1"])
        .args(["--filter-platform", &host_triple()])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let manifest_path = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "rbl-analysis")
        .expect("rbl-analysis in the dependency graph")["manifest_path"]
        .as_str()
        .unwrap()
        .to_string();
    // <checkout>/crates/rbl-analysis/Cargo.toml -> <checkout>/rust-toolchain.toml
    let checkout = Path::new(&manifest_path)
        .ancestors()
        .nth(3)
        .expect("manifest is three levels below the checkout");
    let upstream = checkout.join("rust-toolchain.toml");
    let theirs = std::fs::read_to_string(&upstream)
        .unwrap_or_else(|e| panic!("reading {}: {e}", upstream.display()));
    let ours = std::fs::read_to_string(root.join("rust-toolchain.toml")).unwrap();
    assert_eq!(channel(&ours), channel(&theirs));
}

/// One `lofty` in the graph: ours and `rbl-db`'s unify. A candidate upstream
/// that moves lofty (a new minor, a different feature set that splits the
/// copy) fails here, in the canary's `cargo test`, as BROKEN: the tag writer
/// must be re-checked against the new reader before the pin moves.
#[test]
fn there_is_exactly_one_lofty_in_the_graph() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--offline", "--format-version", "1"])
        .args(["--filter-platform", &host_triple()])
        .current_dir(workspace_root())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let versions: Vec<&str> = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"] == "lofty")
        .map(|p| p["version"].as_str().unwrap())
        .collect();
    assert_eq!(
        versions.len(),
        1,
        "expected one lofty in the graph, found {versions:?}"
    );
}
