//! The library-path to local-path map.

use std::fmt;

/// `;`-separated `from=to` pairs: a library path prefix and the local prefix
/// it maps to. Moved from the golden tool; behaviour unchanged, except that
/// an error reads `path map: ...` where the golden tool's said
/// `RBX_GOLDEN_PATH_MAP: ...` (S4 adds the variable name when it wraps this).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PathMap(Vec<(String, String)>);

fn norm(s: &str) -> String {
    s.replace('\\', "/")
}

fn trim_slash(s: &str) -> &str {
    s.strip_suffix('/').unwrap_or(s)
}

impl PathMap {
    /// Parses `from=to;from=to`. Blank parts are skipped; a part without `=`
    /// or with an empty side is an error. Backslashes read as `/`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut pairs = Vec::new();
        for part in spec.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (from, to) = part
                .split_once('=')
                .ok_or_else(|| format!("path map: `{part}` is not from=to"))?;
            if from.trim().is_empty() || to.trim().is_empty() {
                return Err(format!("path map: `{part}` has an empty side"));
            }
            pairs.push((norm(from.trim()), norm(to.trim())));
        }
        Ok(Self(pairs))
    }

    /// True when there are no pairs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Rewrites a library path through the longest pair whose `from` is a
    /// prefix on a folder boundary (`/a/b` matches `/a/b/c`, not `/a/bc`). A
    /// path no pair matches is returned unchanged (with backslashes read as
    /// `/`).
    #[must_use]
    pub fn apply(&self, library_path: &str) -> String {
        let path = norm(library_path);
        let best = self
            .0
            .iter()
            .filter(|(from, _)| {
                let from = trim_slash(from);
                path == from
                    || path
                        .strip_prefix(from)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|(from, _)| from.len());
        match best {
            Some((from, to)) => format!("{}{}", trim_slash(to), &path[trim_slash(from).len()..]),
            None => path,
        }
    }
}

/// The spec back: `from=to;from=to`. Parsing it gives an equal map.
impl fmt::Display for PathMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (from, to)) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(";")?;
            }
            write!(f, "{from}={to}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_pairs_longest_prefix_and_boundary() {
        let m = PathMap::parse("/lib/music=/mnt/a; /lib/music/new=/mnt/b ;/other=/mnt/c").unwrap();
        assert_eq!(m.apply("/lib/music/x/1.mp3"), "/mnt/a/x/1.mp3");
        assert_eq!(m.apply("/lib/music/new/2.mp3"), "/mnt/b/2.mp3");
        assert_eq!(m.apply("/other/3.mp3"), "/mnt/c/3.mp3");
        // Not a folder boundary: a non-matching prefix stays as it is.
        assert_eq!(m.apply("/lib/musicbox/4.mp3"), "/lib/musicbox/4.mp3");
        assert_eq!(m.apply("/elsewhere/5.mp3"), "/elsewhere/5.mp3");
        // Trailing slashes and backslashes are tolerated.
        let w = PathMap::parse("C:\\Music\\=/mnt/w/").unwrap();
        assert_eq!(w.apply("C:\\Music\\a\\b.mp3"), "/mnt/w/a/b.mp3");
    }

    #[test]
    fn rejects_malformed_pairs() {
        assert!(PathMap::parse("nope").is_err());
        assert!(PathMap::parse("=/x").is_err());
        assert!(PathMap::parse("/x=").is_err());
        assert_eq!(PathMap::parse("").unwrap(), PathMap::default());
    }

    #[test]
    fn empty_and_display_round_trip() {
        assert!(PathMap::default().is_empty());
        assert_eq!(PathMap::default().to_string(), "");
        let m = PathMap::parse("/a=/b; C:\\Music\\=/mnt/w/").unwrap();
        assert!(!m.is_empty());
        assert_eq!(m.to_string(), "/a=/b;C:/Music/=/mnt/w/");
        assert_eq!(PathMap::parse(&m.to_string()).unwrap(), m);
    }
}
