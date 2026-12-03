//! Command-line flags and environment, parsed by hand (no `clap`).

use std::path::PathBuf;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub force: bool,
    pub set: Option<String>,
    pub baseline: Option<String>,
    pub baseline_file: Option<PathBuf>,
    pub results_out: Option<PathBuf>,
    pub label: Option<String>,
}

/// Flags each command accepts.
fn allowed(command: &str) -> &'static [&'static str] {
    match command {
        "corpus" => &["force"],
        "baseline" => &["set", "force"],
        "compare" => &["set", "baseline", "baseline-file", "results-out", "label"],
        "agree" => &["label"],
        _ => &[],
    }
}

pub fn parse(command: &str, rest: &[String]) -> Result<Args, String> {
    let ok = allowed(command);
    let mut args = Args::default();
    let mut it = rest.iter();
    while let Some(raw) = it.next() {
        let Some(flag) = raw.strip_prefix("--") else {
            return Err(format!("unexpected argument `{raw}`"));
        };
        let (name, inline) = match flag.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (flag, None),
        };
        if !ok.contains(&name) {
            return Err(format!("`{command}` does not take --{name}"));
        }
        if name == "force" {
            if inline.is_some() {
                return Err("--force takes no value".into());
            }
            args.force = true;
            continue;
        }
        let value = match inline {
            Some(v) => v,
            None => it
                .next()
                .cloned()
                .ok_or_else(|| format!("--{name} needs a value"))?,
        };
        match name {
            "set" => args.set = Some(value),
            "baseline" => args.baseline = Some(value),
            "baseline-file" => args.baseline_file = Some(PathBuf::from(value)),
            "results-out" => args.results_out = Some(PathBuf::from(value)),
            _ => args.label = Some(value),
        }
    }
    Ok(args)
}

/// The golden folder: `RBX_GOLDEN_DIR`, else `golden/local` in the checkout.
pub fn golden_dir() -> PathBuf {
    match std::env::var_os("RBX_GOLDEN_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from("golden/local"),
    }
}

/// The audio folder (`RBX_GOLDEN_AUDIO_ROOT`); it must exist.
pub fn audio_root() -> Result<PathBuf, String> {
    let root = std::env::var_os("RBX_GOLDEN_AUDIO_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or("RBX_GOLDEN_AUDIO_ROOT is not set")?;
    if root.is_dir() {
        Ok(root)
    } else {
        Err(format!(
            "RBX_GOLDEN_AUDIO_ROOT is not a folder: {}",
            root.display()
        ))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn parses_flags_with_and_without_equals() {
        let a = parse(
            "compare",
            &v(&["--set", "default", "--baseline=v1", "--label", "x"]),
        )
        .unwrap();
        assert_eq!(a.set.as_deref(), Some("default"));
        assert_eq!(a.baseline.as_deref(), Some("v1"));
        assert_eq!(a.label.as_deref(), Some("x"));
        assert!(parse("corpus", &v(&["--force"])).unwrap().force);
    }

    #[test]
    fn rejects_unknown_misplaced_and_valueless() {
        assert!(parse("corpus", &v(&["--set", "default"])).is_err());
        assert!(parse("compare", &v(&["--set"])).is_err());
        assert!(parse("compare", &v(&["stray"])).is_err());
        assert!(parse("corpus", &v(&["--force=1"])).is_err());
        assert!(parse("reference", &v(&["--force"])).is_err());
    }
}
