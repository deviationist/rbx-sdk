//! The library-path to local-path map.

use std::fmt;

/// Why a path map spec did not parse. The messages read `path map: ...`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathMapError {
    /// A part with no `=`.
    #[error("path map: `{0}` is not from=to")]
    NotAPair(String),
    /// A part with nothing on one side of the `=`.
    #[error("path map: `{0}` has an empty side")]
    EmptySide(String),
}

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
    pub fn parse(spec: &str) -> Result<Self, PathMapError> {
        let mut pairs = Vec::new();
        for part in spec.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (from, to) = part
                .split_once('=')
                .ok_or_else(|| PathMapError::NotAPair(part.to_string()))?;
            if from.trim().is_empty() || to.trim().is_empty() {
                return Err(PathMapError::EmptySide(part.to_string()));
            }
            pairs.push((norm(from.trim()), norm(to.trim())));
        }
        Ok(Self(pairs))
    }

    /// Parses every spec (each one `from=to;from=to`, as for [`parse`](Self::parse))
    /// and merges them in order, as repeated `--path-map` flags would. The
    /// first bad spec is the error.
    pub fn parse_many<I, S>(specs: I) -> Result<Self, PathMapError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut map = Self::default();
        for spec in specs {
            map.extend(Self::parse(spec.as_ref())?);
        }
        Ok(map)
    }

    /// Adds the pairs of `other` after this map's own. Of two pairs with
    /// equally long `from` that match a path, the later one wins, so the last
    /// spec has the last word.
    pub fn extend(&mut self, other: PathMap) {
        self.0.extend(other.0);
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
    fn errors_are_typed_and_keep_their_text() {
        assert_eq!(
            PathMap::parse("nope").unwrap_err(),
            PathMapError::NotAPair("nope".into())
        );
        assert_eq!(
            PathMap::parse("/a=").unwrap_err(),
            PathMapError::EmptySide("/a=".into())
        );
        assert_eq!(
            PathMap::parse("nope").unwrap_err().to_string(),
            "path map: `nope` is not from=to"
        );
        assert_eq!(
            PathMap::parse("=/x").unwrap_err().to_string(),
            "path map: `=/x` has an empty side"
        );
    }

    #[test]
    fn maps_merge_in_order_and_the_last_equal_prefix_wins() {
        let m = PathMap::parse_many(["/a=/one", "/b/c=/two;/b=/three", ""]).unwrap();
        assert_eq!(m.to_string(), "/a=/one;/b/c=/two;/b=/three");
        assert_eq!(m.apply("/a/x"), "/one/x");
        assert_eq!(m.apply("/b/c/x"), "/two/x");
        assert_eq!(m.apply("/b/x"), "/three/x");
        let later = PathMap::parse_many(["/a=/old", "/a=/new"]).unwrap();
        assert_eq!(later.apply("/a/x"), "/new/x");
        assert_eq!(
            PathMap::parse_many(Vec::<String>::new()).unwrap(),
            PathMap::default()
        );
        assert!(PathMap::parse_many(["/a=/b", "bad"]).is_err());
        let mut base = PathMap::parse("/a=/b").unwrap();
        base.extend(PathMap::parse("/c=/d").unwrap());
        assert_eq!(base.to_string(), "/a=/b;/c=/d");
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
