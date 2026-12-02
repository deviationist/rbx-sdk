//! Pin checks: the version constant and the toolchain file agree with the
//! workspace pin.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The `tag` or `rev` value of the `rbl-analysis` entry in the workspace
/// manifest (a canary `rev` build rewrites it).
fn pin_value(manifest: &str) -> String {
    let line = manifest
        .lines()
        .find(|l| l.trim_start().starts_with("rbl-analysis") && l.contains("git"))
        .expect("rbl-analysis pin line in the workspace Cargo.toml");
    for key in ["tag", "rev"] {
        if let Some(i) = line.find(&format!("{key} = \"")) {
            let rest = &line[i + key.len() + 4..];
            return rest[..rest.find('"').unwrap()].to_string();
        }
    }
    panic!("no tag or rev in {line}");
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
    assert_eq!(rbx_sdk::UPSTREAM_TAG, pin_value(&manifest));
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
