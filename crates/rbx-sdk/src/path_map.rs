//! The library-path to local-path map, in both directions, and the one
//! lexical normaliser every path comparison goes through.
//!
//! The rules are written out in `docs/library.md` (*Path map*). In short:
//!
//! - [`normalize`] puts a path in its normal form by its text alone.
//! - A pair `from=to` **covers** a path when the normal form of the path is
//!   the normal form of `from` or lies under it on a folder boundary.
//! - [`PathMap::map_path`] sends a library path through the pair with the
//!   longest normalised `from` that covers it (the later of equals).
//! - [`PathMap::reverse`] is the preimage of [`PathMap::apply`]: every
//!   library path that `apply` sends to a given local path.
//! - [`PathMap::library_path_for`] picks the one library path a write stores
//!   for a local path: the lookup rule backwards, the longest `to` winning.

use std::fmt;

use serde::{Deserialize, Serialize};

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

/// One `from=to` pair: as stored (and printed), and in normal form (what every
/// comparison uses).
#[derive(Clone, PartialEq, Eq)]
struct Pair {
    from: String,
    to: String,
    /// `normalize(from)`. Empty when `from` names no folder (`.`).
    from_normal: String,
    /// `normalize(to)`. Empty when `to` names no folder (`.`).
    to_normal: String,
}

impl Pair {
    fn new(from: String, to: String) -> Self {
        Self {
            from_normal: normalize(&from),
            to_normal: normalize(&to),
            from,
            to,
        }
    }

    /// False for a pair with a side that names no folder (it normalises to
    /// nothing: `.`, `a/..`). Such a pair matches no path in either direction.
    fn is_live(&self) -> bool {
        !self.from_normal.is_empty() && !self.to_normal.is_empty()
    }
}

/// `;`-separated `from=to` pairs: a library path prefix and the local prefix
/// it maps to. A parse error reads `path map: ...`; a head that takes the
/// spec from a variable or a flag puts that name in front.
///
/// The pairs are stored and printed as given (with backslashes read as `/`);
/// they are compared in their normal form ([`normalize`]).
#[derive(Default, Clone, PartialEq, Eq)]
pub struct PathMap(Vec<Pair>);

/// The pairs as stored, as `0.2.0` printed them.
impl fmt::Debug for PathMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pairs: Vec<(&str, &str)> = self.pairs().collect();
        f.debug_tuple("PathMap").field(&pairs).finish()
    }
}

/// The library path to store for a local path ([`PathMap::library_path_for`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LibraryPathFor {
    /// The library path, in normal form.
    pub path: String,
    /// The pair that maps `path` back to the local path, in map order (as
    /// [`PathMap::pairs`] counts); `None` when the local path is stored as
    /// it is.
    pub pair_index: Option<usize>,
}

/// The pair a library path went through and where it lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedPath {
    /// The pair's index in map order (as [`PathMap::pairs`] counts).
    pub pair: usize,
    /// The local path, in normal form.
    pub path: String,
}

fn norm(s: &str) -> String {
    s.replace('\\', "/")
}

/// A path in its normal form, by its text alone (no file system access, no
/// symlink resolution):
///
/// - backslashes read as `/`;
/// - runs of `/` become one;
/// - `.` segments are dropped;
/// - `..` removes the segment before it; at the root it is dropped, at the
///   start of a relative path it is kept;
/// - a trailing `/` is dropped, except the root `/` itself.
///
/// The empty path stays empty, and so does a relative path that names
/// nothing (`.`, `a/..`). A drive letter is an ordinary first segment
/// (`C:\Music\..\x` is `C:/x`).
#[must_use]
pub fn normalize(path: &str) -> String {
    let absolute = path.starts_with(['/', '\\']);
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(&last) if last != ".." => {
                    parts.pop();
                }
                // Nothing is above the root; a relative path keeps the climb.
                _ if absolute => {}
                _ => parts.push(".."),
            },
            name => parts.push(name),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

/// `scheme://` at the start of `path`, as a URL has it (`file://`,
/// `https://`). A scheme counts only with `//` after its colon, so a first
/// folder whose name contains a colon (`Artist: Live/x.mp3`, `Live:/x.mp3`)
/// is not one.
fn has_scheme(path: &str) -> bool {
    let Some((head, rest)) = path.split_once(':') else {
        return false;
    };
    let mut chars = head.chars();
    rest.starts_with("//")
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// A drive form at the start of `path`: one ASCII letter, `:`, then `/` or
/// `\` (`C:/`, `c:\`).
fn has_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic())
}

/// Whether a head (a command-line tool) should join its working directory to
/// `path` before looking it up: the path contains a `/`, does not start with
/// one, has no `\`, and does not start with a drive (`C:/`) or a URL scheme
/// (`file://`, `https://`: a scheme counts only when `//` follows its colon).
/// A first folder whose name contains a colon (`Artist: Live/x.mp3`,
/// `Live:/x.mp3`) is relative; only a drive `X:/` or a `scheme://` is not.
///
/// The SDK never joins a working directory itself. A bare name (`a.mp3`) is
/// not relative in this sense: it is matched as a library path written that
/// way (write `./a.mp3` for a file in the working directory).
#[must_use]
pub fn is_cwd_relative(path: &str) -> bool {
    path.contains('/')
        && !path.starts_with('/')
        && !path.contains('\\')
        && !has_drive(path)
        && !has_scheme(path)
}

/// What is left of `path` below `folder` (no leading `/`; empty when the two
/// are equal), or `None` when `path` is neither `folder` nor inside it. Both
/// in normal form.
///
/// The match is on a folder boundary (`/a/b` holds `/a/b/c`, not `/a/bc`).
/// The root holds every absolute path. An empty `folder` names no folder and
/// holds nothing. A rest that starts with `..` climbs out of the folder
/// (`../../x` is not inside `..`), so it is not inside either.
fn below<'a>(folder: &str, path: &'a str) -> Option<&'a str> {
    let rest = if folder.is_empty() {
        return None;
    } else if folder == "/" {
        path.strip_prefix('/')?
    } else if path == folder {
        ""
    } else {
        path.strip_prefix(folder)?.strip_prefix('/')?
    };
    (rest != ".." && !rest.starts_with("../")).then_some(rest)
}

/// `folder` followed by `rest`, as [`below`] split them. `folder` is in
/// normal form and not empty, so the result is in normal form too.
fn join(folder: &str, rest: &str) -> String {
    if rest.is_empty() {
        folder.to_string()
    } else if folder == "/" {
        format!("/{rest}")
    } else {
        format!("{folder}/{rest}")
    }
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
            pairs.push(Pair::new(norm(from.trim()), norm(to.trim())));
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

    /// The pairs as stored (`from`, `to`), in map order. Their normal forms
    /// are [`normalize`] of each side.
    pub fn pairs(&self) -> impl ExactSizeIterator<Item = (&str, &str)> + '_ {
        self.0.iter().map(|p| (p.from.as_str(), p.to.as_str()))
    }

    /// [`Self::map_path`] for a path already in normal form.
    fn map_normal(&self, path: &str) -> Option<MappedPath> {
        self.0
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.is_live())
            .filter_map(|(at, pair)| Some((at, pair, below(&pair.from_normal, path)?)))
            // The longest `from`; `max_by_key` keeps the last of equals.
            .max_by_key(|(_, pair, _)| pair.from_normal.len())
            .map(|(at, pair, rest)| MappedPath {
                pair: at,
                path: join(&pair.to_normal, rest),
            })
    }

    /// Sends a library path through the map: the pair with the longest
    /// normalised `from` that covers `normalize(library_path)` on a folder
    /// boundary (`/a/b` covers `/a/b/c`, not `/a/bc`), the later pair of
    /// equals, gives its normalised `to` plus the rest of the path. `None`
    /// when no pair covers the path.
    ///
    /// Pairs are compared by their normalised `from`, so `/a/` and `/a` are
    /// the same prefix (the later pair wins). A pair with a side that names
    /// no folder (`.`) covers nothing, and neither the empty path nor one
    /// that normalises to nothing is ever covered.
    #[must_use]
    pub fn map_path(&self, library_path: &str) -> Option<MappedPath> {
        if self.0.is_empty() {
            return None;
        }
        self.map_normal(&normalize(library_path))
    }

    /// The local path of a library path: [`Self::map_path`]'s path when a
    /// pair covers it (in normal form); otherwise the path as given, with
    /// backslashes read as `/` and nothing else changed.
    #[must_use]
    pub fn apply(&self, library_path: &str) -> String {
        self.map_path(library_path)
            .map_or_else(|| norm(library_path), |mapped| mapped.path)
    }

    /// Every library path, in normal form, that [`Self::apply`] sends to
    /// `normalize(local_path)`: the preimage of `apply`.
    ///
    /// One candidate per pair whose normalised `to` covers the local path
    /// (the pair's normalised `from` plus the rest), kept only when
    /// [`Self::map_path`] really sends it there (a longer or later pair may
    /// claim it instead); then the local path itself when no pair's `from`
    /// covers it (an unmapped path is its own local path). In pair order, the
    /// path itself last; no duplicates.
    ///
    /// So for every `q` in `reverse(p)`, `apply(q) == normalize(p)`; and for
    /// every library path `q` that is not empty, `normalize(q)` is in
    /// `reverse(apply(q))`. Several answers mean several library paths share
    /// one local path (a many-to-one map); none means some pair's `from`
    /// covers the path but no pair maps anything onto it.
    #[must_use]
    pub fn reverse(&self, local_path: &str) -> Vec<String> {
        let local = normalize(local_path);
        let mut out: Vec<String> = Vec::new();
        for pair in self.0.iter().filter(|pair| pair.is_live()) {
            let Some(rest) = below(&pair.to_normal, &local) else {
                continue;
            };
            let candidate = join(&pair.from_normal, rest);
            if !out.contains(&candidate)
                && self
                    .map_normal(&candidate)
                    .is_some_and(|mapped| mapped.path == local)
            {
                out.push(candidate);
            }
        }
        if self.map_normal(&local).is_none() {
            out.push(local);
        }
        out
    }

    /// True when some pair's `to` covers `local_path` on a folder boundary
    /// (both in normal form): the path lies under a local prefix the map
    /// names. False for the empty map.
    ///
    /// It says where the path lies, not that a library path maps onto it
    /// ([`Self::reverse`] answers that).
    #[must_use]
    pub fn covers_local(&self, local_path: &str) -> bool {
        let local = normalize(local_path);
        self.0
            .iter()
            .any(|pair| pair.is_live() && below(&pair.to_normal, &local).is_some())
    }

    /// The library path a write stores for `local_path`: the lookup rule
    /// backwards.
    ///
    /// The local path is taken in normal form ([`normalize`]). Of the pairs
    /// whose normalised `to` covers it, each gives a candidate (its
    /// normalised `from` plus the rest), kept only when [`Self::map_path`]
    /// sends the candidate back to the local path through that same pair;
    /// the candidate of the pair with the longest normalised `to` wins, the
    /// later pair of equals. No candidate (the empty map included): the
    /// local path itself, with `pair_index: None`.
    ///
    /// Pairs map prefixes on folder boundaries, so a pair whose `to` is a
    /// folder never changes the file name. Mapping correctly is the
    /// caller's job: nothing here looks at a file.
    ///
    /// The result is always in [`Self::reverse`] of the local path when that
    /// is not empty, so `apply(result) == normalize(local_path)`; when
    /// `reverse` is empty (some pair's `from` covers the local path but no
    /// pair maps anything onto it) the local path itself is stored.
    #[must_use]
    pub fn library_path_for(&self, local_path: &str) -> LibraryPathFor {
        let local = normalize(local_path);
        let best = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, pair)| pair.is_live())
            .filter_map(|(at, pair)| {
                let rest = below(&pair.to_normal, &local)?;
                let candidate = join(&pair.from_normal, rest);
                let back = self.map_normal(&candidate)?;
                (back.pair == at && back.path == local).then_some((at, pair, candidate))
            })
            // The longest `to`; `max_by_key` keeps the last of equals.
            .max_by_key(|(_, pair, _)| pair.to_normal.len());
        match best {
            Some((at, _, path)) => LibraryPathFor {
                path,
                pair_index: Some(at),
            },
            None => LibraryPathFor {
                path: local,
                pair_index: None,
            },
        }
    }
}

/// The spec back: `from=to;from=to`. Parsing it gives an equal map.
impl fmt::Display for PathMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (from, to)) in self.pairs().enumerate() {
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

    // ------------------------------------------------------ the normaliser

    #[test]
    fn normalize_table() {
        let table = [
            // Backslashes read as `/`.
            ("C:\\Music\\a.mp3", "C:/Music/a.mp3"),
            ("\\a\\b", "/a/b"),
            ("\\", "/"),
            // Runs of `/` become one.
            ("/a//b///c", "/a/b/c"),
            ("//", "/"),
            ("//a", "/a"),
            // `.` segments are dropped.
            ("/a/./b", "/a/b"),
            ("/./", "/"),
            ("./a", "a"),
            (".", ""),
            // `..` removes the segment before it.
            ("/a/../b", "/b"),
            ("/a/b/../../c", "/c"),
            ("a/b/../c", "a/c"),
            ("a/..", ""),
            // At the root it is dropped.
            ("/..", "/"),
            ("/../a", "/a"),
            ("/a/../../b", "/b"),
            // At the start of a relative path it is kept.
            ("../a", "../a"),
            ("../../a", "../../a"),
            ("a/../../b", "../b"),
            ("..", ".."),
            // A trailing `/` is dropped, the root's own is not.
            ("/a/", "/a"),
            ("/a/b//", "/a/b"),
            ("a/", "a"),
            ("/", "/"),
            // The empty path stays empty.
            ("", ""),
            // A drive letter is an ordinary first segment.
            ("C:\\Music\\..\\x", "C:/x"),
            ("C:/Music/", "C:/Music"),
            // A bare name, and paths already in normal form.
            ("a.mp3", "a.mp3"),
            ("no-slash.mp3", "no-slash.mp3"),
            (
                "/library-prefix/music/alpha/x.mp3",
                "/library-prefix/music/alpha/x.mp3",
            ),
            // URI-like text is only text: its `//` is a run of slashes.
            ("file:///x/a.mp3", "file:/x/a.mp3"),
        ];
        for (given, want) in table {
            assert_eq!(normalize(given), want, "normalize({given:?})");
            assert_eq!(normalize(want), want, "{want:?} is a normal form");
        }
    }

    #[test]
    fn is_cwd_relative_table() {
        for yes in [
            "a/b",
            "./a",
            "../a",
            "music/alpha/x.mp3",
            "./a:b/c.mp3",
            // A first folder whose name contains a colon is relative; only a
            // drive `X:/` or a `scheme://` is not.
            "Artist: Live/x.mp3",
            "Live:/x.mp3",
            "a:b/c.mp3",
            "A: Live/x.mp3",
            "C:x/y",
            "file:/x",
        ] {
            assert!(is_cwd_relative(yes), "{yes:?} is relative");
        }
        for no in [
            "/a",
            "/",
            "a.mp3",
            ".",
            "C:/x",
            "C:\\x",
            "c:/x",
            "Music\\x",
            "a/b\\c",
            "file:///x",
            "https://host/a.mp3",
            "https://h/x",
            "HTTP://h/x",
            "",
        ] {
            assert!(!is_cwd_relative(no), "{no:?} is not relative");
        }
    }

    // ------------------------------------------------------- the map table

    fn map(spec: &str) -> PathMap {
        PathMap::parse(spec).unwrap()
    }

    fn mapped(m: &PathMap, library_path: &str) -> Option<(usize, String)> {
        m.map_path(library_path).map(|p| (p.pair, p.path))
    }

    #[test]
    fn one_pair_both_ways() {
        let m = map("/lib=/mnt");
        assert_eq!(mapped(&m, "/lib/a/1.mp3"), Some((0, "/mnt/a/1.mp3".into())));
        assert_eq!(mapped(&m, "/lib"), Some((0, "/mnt".into())));
        assert_eq!(mapped(&m, "/library/1.mp3"), None, "a folder boundary");
        assert_eq!(mapped(&m, "/elsewhere/1.mp3"), None);
        assert_eq!(mapped(&m, ""), None, "the empty path is never mapped");
        assert_eq!(m.apply(""), "");
        // The library path the pair maps there, then the path itself: no
        // `from` covers it, so a library path written that way would have
        // this local path too.
        assert_eq!(m.reverse("/mnt/a/1.mp3"), ["/lib/a/1.mp3", "/mnt/a/1.mp3"]);
        assert_eq!(m.reverse("/mnt"), ["/lib", "/mnt"]);
        // Not on a folder boundary of `to`: no pair maps anything there.
        assert_eq!(m.reverse("/mntx/1.mp3"), ["/mntx/1.mp3"]);
        // The pairs come back as stored, in map order.
        assert_eq!(m.pairs().len(), 1);
        assert_eq!(m.pairs().collect::<Vec<_>>(), [("/lib", "/mnt")]);
    }

    #[test]
    fn a_mapped_path_is_normalised_and_an_unmapped_one_is_left_alone() {
        let m = map("/a=/x");
        // A doubled slash, `.`, `..` and a trailing slash in a library path
        // that a pair covers: the local path is clean.
        assert_eq!(m.apply("/a//b/1.mp3"), "/x/b/1.mp3");
        assert_eq!(m.apply("/a/./b/../c/1.mp3"), "/x/c/1.mp3");
        assert_eq!(m.apply("/a/b/"), "/x/b");
        assert_eq!(m.apply("\\a\\b\\1.mp3"), "/x/b/1.mp3");
        // The match is made on the normal form: `..` can lead into a pair's
        // folder or out of it.
        assert_eq!(m.apply("/z/../a/1.mp3"), "/x/1.mp3");
        assert_eq!(m.apply("/a/../b/1.mp3"), "/a/../b/1.mp3");
        // No pair covers these: only backslashes are read as `/`, as 0.2.0 did.
        assert_eq!(m.apply("/b//c/./1.mp3"), "/b//c/./1.mp3");
        assert_eq!(m.apply("/b/c/"), "/b/c/");
        assert_eq!(m.apply("C:\\b\\..\\1.mp3"), "C:/b/../1.mp3");
        // The stored pair may itself be untidy: it is compared in normal form
        // and printed as given.
        let untidy = map("/lib/./music//=/mnt/../srv/music/");
        assert_eq!(untidy.to_string(), "/lib/./music//=/mnt/../srv/music/");
        assert_eq!(untidy.apply("/lib/music/1.mp3"), "/srv/music/1.mp3");
        assert_eq!(
            untidy.reverse("/srv/music/1.mp3"),
            ["/lib/music/1.mp3", "/srv/music/1.mp3"]
        );
    }

    #[test]
    fn nested_froms() {
        let m = map("/a=/x;/a/b=/y");
        assert_eq!(mapped(&m, "/a/1"), Some((0, "/x/1".into())));
        assert_eq!(mapped(&m, "/a/b/1"), Some((1, "/y/1".into())));
        assert_eq!(m.reverse("/x/1"), ["/a/1", "/x/1"]);
        assert_eq!(m.reverse("/y/1"), ["/a/b/1", "/y/1"]);
        // `/x/b/1` would be `/a/b/1` through the first pair, but the longer
        // pair claims that path (`apply("/a/b/1")` is `/y/1`). Nothing maps
        // onto `/x/b/1`; no `from` covers it, so it is its own library path.
        assert_eq!(m.apply("/a/b/1"), "/y/1");
        assert_eq!(m.reverse("/x/b/1"), ["/x/b/1"]);
        // The order of the pairs does not matter for nested prefixes.
        let swapped = map("/a/b=/y;/a=/x");
        assert_eq!(mapped(&swapped, "/a/b/1"), Some((0, "/y/1".into())));
        assert_eq!(swapped.reverse("/x/b/1"), ["/x/b/1"]);
    }

    #[test]
    fn many_to_one_gives_every_library_path() {
        let m = map("/A=/m;/B=/m");
        assert_eq!(m.apply("/A/1"), "/m/1");
        assert_eq!(m.apply("/B/1"), "/m/1");
        // Both pairs' paths, in pair order, then the path itself: an unmapped
        // library path `/m/1` would have that local path too.
        assert_eq!(m.reverse("/m/1"), ["/A/1", "/B/1", "/m/1"]);
        // Nested local prefixes collide the same way.
        let nested = map("/A=/m;/B=/m/sub");
        assert_eq!(nested.apply("/A/sub/1"), "/m/sub/1");
        assert_eq!(nested.apply("/B/1"), "/m/sub/1");
        assert_eq!(nested.reverse("/m/sub/1"), ["/A/sub/1", "/B/1", "/m/sub/1"]);
        // A library prefix that is also a local prefix: the path is covered,
        // so it is not its own library path.
        let chained = map("/A=/B;/B=/C");
        assert_eq!(chained.reverse("/B/1"), ["/A/1"]);
        assert_eq!(chained.reverse("/C/1"), ["/B/1", "/C/1"]);
    }

    #[test]
    fn of_two_pairs_with_an_equal_from_the_later_wins() {
        let m = map("/a=/x;/a=/y");
        assert_eq!(mapped(&m, "/a/1"), Some((1, "/y/1".into())));
        // The earlier pair is shadowed: nothing maps onto its local prefix.
        assert_eq!(m.reverse("/y/1"), ["/a/1", "/y/1"]);
        assert_eq!(m.reverse("/x/1"), ["/x/1"]);
    }

    /// The tie rule. `0.2.0` compared pairs by the stored `from`, trailing
    /// slash included, so `/a/` beat `/a` and `/a/1` went to `/x/1`. Pairs are
    /// now compared by their normalised `from`: the two are equal and the
    /// later one wins.
    #[test]
    fn a_trailing_slash_from_no_longer_beats_an_equal_one() {
        let m = map("/a/=/x;/a=/y");
        assert_eq!(apply_0_2_0(&m, "/a/1"), "/x/1");
        assert_eq!(m.apply("/a/1"), "/y/1");
        assert_eq!(mapped(&m, "/a/1"), Some((1, "/y/1".into())));
        assert_eq!(m.reverse("/y/1"), ["/a/1", "/y/1"]);
        // Nothing maps onto `/x/1`, and no `from` covers it: only itself.
        assert_eq!(m.reverse("/x/1"), ["/x/1"]);
        // The other order: the trailing-slash pair is the later one and wins,
        // as it did before.
        let other = map("/a=/y;/a/=/x");
        assert_eq!(apply_0_2_0(&other, "/a/1"), "/x/1");
        assert_eq!(other.apply("/a/1"), "/x/1");
    }

    #[test]
    fn identity_pair() {
        let m = map("/a=/a");
        assert_eq!(mapped(&m, "/a/1"), Some((0, "/a/1".into())));
        // Through the pair, once: the path itself is covered, so not added.
        assert_eq!(m.reverse("/a/1"), ["/a/1"]);
        assert_eq!(m.reverse("/b/1"), ["/b/1"]);
    }

    #[test]
    fn the_root_as_from_and_as_to() {
        let from_root = map("/=/mnt");
        assert_eq!(from_root.apply("/a/1"), "/mnt/a/1");
        assert_eq!(from_root.apply("/"), "/mnt");
        // The root covers absolute paths only.
        assert_eq!(mapped(&from_root, "a/1"), None);
        assert_eq!(mapped(&from_root, "C:/a/1"), None);
        assert_eq!(mapped(&from_root, ""), None);
        assert_eq!(from_root.reverse("/mnt/a/1"), ["/a/1"]);
        assert_eq!(from_root.reverse("/mnt"), ["/"]);
        // Every absolute path is covered, so none is its own library path.
        assert_eq!(from_root.reverse("/elsewhere/1"), Vec::<String>::new());
        assert_eq!(from_root.reverse("a/1"), ["a/1"]);

        let to_root = map("/a=/");
        assert_eq!(to_root.apply("/a/b/1"), "/b/1");
        assert_eq!(to_root.apply("/a"), "/");
        assert_eq!(to_root.reverse("/b/1"), ["/a/b/1", "/b/1"]);
        assert_eq!(to_root.reverse("/"), ["/a", "/"]);
        // `/a/1` is `/a/a/1` through the pair; itself it is covered.
        assert_eq!(to_root.reverse("/a/1"), ["/a/a/1"]);
    }

    #[test]
    fn a_backslash_from_reverses_to_the_drive_path() {
        let m = map("C:\\Music=/w");
        assert_eq!(m.apply("C:\\Music\\Juliet\\x.wav"), "/w/Juliet/x.wav");
        assert_eq!(m.apply("C:/Music/Juliet/x.wav"), "/w/Juliet/x.wav");
        assert_eq!(m.reverse("/w/x"), ["C:/Music/x", "/w/x"]);
        assert_eq!(m.reverse("\\w\\x"), ["C:/Music/x", "/w/x"]);
        // Without a pair the drive path is its own local path, and comes
        // back in normal form.
        assert_eq!(PathMap::default().apply("C:\\Music\\x"), "C:/Music/x");
        assert_eq!(PathMap::default().reverse("C:\\Music\\x"), ["C:/Music/x"]);
    }

    #[test]
    fn a_path_some_from_covers_but_no_to_does_reverses_to_nothing() {
        let m = map("/a=/x");
        // `/a/1` as a library path maps to `/x/1`, never to itself, and no
        // pair maps anything onto `/a/1`.
        assert_eq!(m.reverse("/a/1"), Vec::<String>::new());
        assert_eq!(m.reverse("/a"), Vec::<String>::new());
    }

    #[test]
    fn the_empty_map_reverses_every_path_to_its_normal_form() {
        let m = PathMap::default();
        for path in [
            "/a/1.mp3",
            "/a//b/./c/../1.mp3",
            "/a/b/",
            "C:\\Music\\x.wav",
            "no-slash.mp3",
            "music/x.mp3",
            "/",
            "",
        ] {
            assert_eq!(m.reverse(path), [normalize(path)], "{path:?}");
            assert_eq!(m.map_path(path), None);
            assert_eq!(m.apply(path), path.replace('\\', "/"));
        }
    }

    #[test]
    fn relative_prefixes_and_paths_that_climb() {
        let m = map("music=/mnt/music;..=/up");
        assert_eq!(m.apply("music/a/1.mp3"), "/mnt/music/a/1.mp3");
        assert_eq!(m.apply("./music/a/1.mp3"), "/mnt/music/a/1.mp3");
        assert_eq!(
            mapped(&m, "/music/a/1.mp3"),
            None,
            "absolute is not relative"
        );
        assert_eq!(
            m.reverse("/mnt/music/a/1.mp3"),
            ["music/a/1.mp3", "/mnt/music/a/1.mp3"]
        );
        // `../x` is inside `..`; `../../x` climbs out of it.
        assert_eq!(m.apply("../x/1.mp3"), "/up/x/1.mp3");
        assert_eq!(mapped(&m, "../../x/1.mp3"), None);
        assert_eq!(m.reverse("/up/x/1.mp3"), ["../x/1.mp3", "/up/x/1.mp3"]);
        // A relative `to` gives a relative local path.
        let to_relative = map("/lib=music");
        assert_eq!(to_relative.apply("/lib/a/1.mp3"), "music/a/1.mp3");
        assert_eq!(
            to_relative.reverse("music/a/1.mp3"),
            ["/lib/a/1.mp3", "music/a/1.mp3"]
        );
    }

    #[test]
    fn a_pair_with_a_side_that_names_no_folder_matches_nothing() {
        for spec in [".=/x", "a/..=/x", "/a=.", "/a=b/.."] {
            let m = map(spec);
            assert_eq!(m.to_string(), spec, "stored and printed as given");
            for path in ["/a/1", "a/1", "./a/1", "1.mp3", ".", "", "/x/1", "x/1"] {
                assert_eq!(m.map_path(path), None, "{spec}: {path:?}");
                assert_eq!(m.apply(path), path, "{spec}: {path:?}");
                assert_eq!(m.reverse(path), [normalize(path)], "{spec}: {path:?}");
                assert!(!m.covers_local(path), "{spec}: {path:?}");
            }
        }
    }

    #[test]
    fn covers_local_is_about_the_to_side() {
        let m = map("/lib=/mnt/music;C:\\Music=/mnt/win/");
        for yes in [
            "/mnt/music",
            "/mnt/music/a/1.mp3",
            "/mnt//music/./a/",
            "\\mnt\\win\\x.wav",
        ] {
            assert!(m.covers_local(yes), "{yes:?}");
        }
        for no in [
            "/mnt",
            "/mnt/musicbox/1.mp3",
            "/lib/a/1.mp3",
            "mnt/music/1",
            "",
        ] {
            assert!(!m.covers_local(no), "{no:?}");
        }
        assert!(!PathMap::default().covers_local("/mnt/music/1.mp3"));
        // A shadowed pair's local prefix is still covered: the answer is
        // about where the path lies, not whether a track can map there.
        let shadowed = map("/a=/x;/a=/y");
        assert!(shadowed.covers_local("/x/1"));
        assert_eq!(shadowed.reverse("/x/1"), ["/x/1"]);
    }

    /// The tables of `docs/library.md` (*The normal form*, *Local path to
    /// library path*), so the page cannot drift from the code.
    #[test]
    fn the_tables_in_the_docs() {
        for (path, normal) in [
            (
                "/library-prefix/music//a/./b/../x.mp3",
                "/library-prefix/music/a/x.mp3",
            ),
            ("/library-prefix/music/", "/library-prefix/music"),
            ("C:\\Music\\..\\x.wav", "C:/x.wav"),
            ("/..", "/"),
            ("../a", "../a"),
            ("", ""),
        ] {
            assert_eq!(normalize(path), normal, "{path:?}");
        }
        let table: [(&str, &str, &[&str]); 8] = [
            (
                "/lib=/local",
                "/local/a.mp3",
                &["/lib/a.mp3", "/local/a.mp3"],
            ),
            ("/lib=/local", "/elsewhere/a.mp3", &["/elsewhere/a.mp3"]),
            ("/lib=/local", "/lib/a.mp3", &[]),
            (
                "/A=/m;/B=/m",
                "/m/a.mp3",
                &["/A/a.mp3", "/B/a.mp3", "/m/a.mp3"],
            ),
            ("/a=/x;/a/b=/y", "/x/b/a.mp3", &["/x/b/a.mp3"]),
            ("/a=/x;/a=/y", "/x/a.mp3", &["/x/a.mp3"]),
            ("C:\\Music=/w", "/w/a.wav", &["C:/Music/a.wav", "/w/a.wav"]),
            ("", "/a//b/./x.mp3", &["/a/b/x.mp3"]),
        ];
        for (spec, local, library_paths) in table {
            assert_eq!(map(spec).reverse(local), library_paths, "`{spec}`: {local}");
        }
        // *Library path to local path*: what differs from 0.2.0, in prose.
        assert_eq!(map("/a=/x").apply("/a//b/x.mp3"), "/x/b/x.mp3");
        assert_eq!(map("/a=/x").apply("//a/x.mp3"), "/x/x.mp3");
        assert_eq!(map("/a=/x;/b=/y").apply("/a/../b/x.mp3"), "/y/x.mp3");
        assert_eq!(map("/a//b=/x").apply("/a/b/x.mp3"), "/x/x.mp3");
        assert_eq!(map("music=/m").apply("music/a.mp3"), "/m/a.mp3");
        assert_eq!(map("music=/m").apply("/music/a.mp3"), "/music/a.mp3");
        assert_eq!(map("..=/up").apply("../../x"), "../../x");
    }

    #[test]
    fn debug_prints_the_pairs_as_stored() {
        let m = map("/a=/b;C:\\Music\\=/mnt/w/");
        assert_eq!(
            format!("{m:?}"),
            r#"PathMap([("/a", "/b"), ("C:/Music/", "/mnt/w/")])"#
        );
        assert_eq!(format!("{:?}", PathMap::default()), "PathMap([])");
    }

    // ------------------------------------------------------ the properties

    /// `PathMap::apply` as SDK 0.2.0 had it, kept word for word as the
    /// reference: where the two differ is recorded in the tests below.
    fn apply_0_2_0(map: &PathMap, library_path: &str) -> String {
        fn trim_slash(s: &str) -> &str {
            s.strip_suffix('/').unwrap_or(s)
        }
        let pairs: Vec<(&str, &str)> = map.pairs().collect();
        let path = norm(library_path);
        let best = pairs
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

    /// The pool the enumerated maps are drawn from: every shape of the table
    /// above.
    const POOL: [&str; 12] = [
        "/a=/x",          // one plain pair
        "/a/b=/b",        // nested under `/a`
        "/b=/x/",         // many-to-one with `/a=/x`, a trailing-slash `to`
        "/a/=/b/x",       // a trailing-slash `from`, equal to `/a`
        "/a=/a",          // identity, and another equal `from`
        "/=/x/b",         // the root as `from`, onto a nested local prefix
        "/b=/",           // the root as `to`
        "C:\\a=/x/a",     // a backslash `from` on a drive
        "/x=/a",          // a local prefix that is also a library prefix
        "a=/b",           // a relative `from`
        "/a/../b=/x//a/", // stored untidy on both sides
        ".=/x",           // names no folder: matches nothing
    ];

    /// Every map of up to three pairs of the pool, in every order.
    fn enumerated_maps() -> Vec<PathMap> {
        let many = |specs: &[&str]| PathMap::parse_many(specs).unwrap();
        let mut out = vec![PathMap::default()];
        for (i, first) in POOL.iter().enumerate() {
            out.push(many(&[first]));
            for (j, second) in POOL.iter().enumerate().filter(|(j, _)| *j != i) {
                out.push(many(&[first, second]));
                for (k, third) in POOL.iter().enumerate() {
                    if k != i && k != j {
                        out.push(many(&[first, second, third]));
                    }
                }
            }
        }
        out
    }

    /// Paths of up to three segments from a small alphabet: the names the
    /// pool uses, `.`, `..` and the empty segment (a doubled or trailing
    /// slash). Each absolute and relative; the shorter ones also on a drive
    /// and with backslashes.
    fn enumerated_paths() -> Vec<String> {
        const SEGMENTS: [&str; 6] = ["a", "b", "x", ".", "..", ""];
        let mut sequences: Vec<Vec<&str>> = vec![Vec::new()];
        let mut last = sequences.clone();
        for _ in 0..3 {
            let mut next = Vec::new();
            for sequence in &last {
                for segment in SEGMENTS {
                    let mut longer = sequence.clone();
                    longer.push(segment);
                    next.push(longer);
                }
            }
            sequences.extend(next.iter().cloned());
            last = next;
        }
        let mut out = std::collections::BTreeSet::new();
        for sequence in &sequences {
            let body = sequence.join("/");
            out.insert(format!("/{body}"));
            if sequence.len() <= 2 {
                let backslashed = body.replace('/', "\\");
                out.insert(format!("\\{backslashed}"));
                out.insert(format!("C:\\{backslashed}"));
                out.insert(format!("C:/{body}"));
            }
            out.insert(body);
        }
        out.into_iter().collect()
    }

    #[test]
    fn the_enumeration_holds_what_it_should() {
        let maps = enumerated_maps();
        assert_eq!(maps.len(), 1 + 12 + 12 * 11 + 12 * 11 * 10);
        let paths = enumerated_paths();
        for wanted in [
            "", "/", "a", "/a/b/x", "a/b/x", "C:/a/x", "C:\\a\\x", "\\a\\b", "\\a\\", "/a//b",
            "/a/./b", "/a/../b", "../a", "../../a", "/a/b/", "//a",
        ] {
            assert!(
                paths.iter().any(|p| p == wanted),
                "{wanted:?} is enumerated"
            );
        }
    }

    /// Soundness: every library path `reverse` names really maps to the local
    /// path. And `reverse` never repeats itself, and only names normal forms.
    #[test]
    fn reverse_is_sound_and_has_no_duplicates() {
        let paths = enumerated_paths();
        for m in enumerated_maps() {
            for p in &paths {
                let local = normalize(p);
                let candidates = m.reverse(p);
                for (i, q) in candidates.iter().enumerate() {
                    assert_eq!(m.apply(q), local, "map `{m}`: reverse({p:?}) named {q:?}");
                    assert_eq!(&normalize(q), q, "map `{m}`: {q:?} is a normal form");
                    assert!(
                        !candidates[..i].contains(q),
                        "map `{m}`: reverse({p:?}) repeats {q:?}"
                    );
                }
            }
        }
    }

    /// Completeness: every library path that is not empty is found again from
    /// its local path.
    #[test]
    fn reverse_is_complete() {
        let paths = enumerated_paths();
        for m in enumerated_maps() {
            for q in paths.iter().filter(|q| !q.is_empty()) {
                let local = m.apply(q);
                assert!(
                    m.reverse(&local).contains(&normalize(q)),
                    "map `{m}`: {q:?} maps to {local:?}, whose reverse is {:?}",
                    m.reverse(&local)
                );
            }
        }
    }

    // -------------------------------------------- the path a write stores

    fn stored(m: &PathMap, local: &str) -> (String, Option<usize>) {
        let got = m.library_path_for(local);
        (got.path, got.pair_index)
    }

    #[test]
    fn library_path_for_table() {
        let none = PathMap::default();
        // No map: the local path itself, in normal form.
        assert_eq!(
            stored(&none, "/local/music/a.mp3"),
            ("/local/music/a.mp3".into(), None)
        );
        assert_eq!(
            stored(&none, "/local//music/./x/../a.mp3"),
            ("/local/music/a.mp3".into(), None)
        );
        // A covering pair.
        let one = map("/Volumes/Music=/local/music");
        assert_eq!(
            stored(&one, "/local/music/a/b.mp3"),
            ("/Volumes/Music/a/b.mp3".into(), Some(0))
        );
        // A path no pair covers is stored as it is.
        assert_eq!(
            stored(&one, "/elsewhere/b.mp3"),
            ("/elsewhere/b.mp3".into(), None)
        );
        // Not on a folder boundary of `to`.
        assert_eq!(
            stored(&one, "/local/musicbox/b.mp3"),
            ("/local/musicbox/b.mp3".into(), None)
        );
        // Two pairs: the longest `to` wins, in either order.
        for spec in ["/A=/local;/B=/local/music", "/B=/local/music;/A=/local"] {
            let m = map(spec);
            let want_pair = m.pairs().position(|(from, _)| from == "/B");
            assert_eq!(
                stored(&m, "/local/music/x.mp3"),
                ("/B/x.mp3".into(), want_pair),
                "{spec}"
            );
            let want_pair = m.pairs().position(|(from, _)| from == "/A");
            assert_eq!(
                stored(&m, "/local/other/x.mp3"),
                ("/A/other/x.mp3".into(), want_pair),
                "{spec}"
            );
        }
        // Equal `to`: the later pair wins.
        let tie = map("/A=/m;/B=/m");
        assert_eq!(stored(&tie, "/m/1.mp3"), ("/B/1.mp3".into(), Some(1)));
        let tie = map("/B=/m;/A=/m");
        assert_eq!(stored(&tie, "/m/1.mp3"), ("/A/1.mp3".into(), Some(1)));
        // A shadowed pair (an equal `from` later) maps nothing back.
        let shadowed = map("/a=/x;/a=/y");
        assert_eq!(stored(&shadowed, "/x/1"), ("/x/1".into(), None));
        assert_eq!(stored(&shadowed, "/y/1"), ("/a/1".into(), Some(1)));
        // A drive-letter library prefix, written with backslashes.
        let win = map("C:\\Music=/w");
        assert_eq!(
            stored(&win, "/w/Juliet/x.wav"),
            ("C:/Music/Juliet/x.wav".into(), Some(0))
        );
        // `reverse` is empty here (a `from` covers the path, no pair maps
        // onto it): the local path is stored as it is.
        let covered = map("/a=/x");
        assert_eq!(covered.reverse("/a/1"), Vec::<String>::new());
        assert_eq!(stored(&covered, "/a/1"), ("/a/1".into(), None));
        // The file name is never changed by a folder pair.
        assert_eq!(
            stored(&one, "/local/music/Café Ü.flac").0,
            "/Volumes/Music/Café Ü.flac"
        );
    }

    /// Over every enumerated map and path: the result is in `reverse` when
    /// `reverse` is not empty (so `apply` gives the local path back), the
    /// local path itself otherwise; with no map it is the normal form; the
    /// pair index names the pair `map_path` uses.
    #[test]
    fn library_path_for_properties() {
        let paths = enumerated_paths();
        for m in enumerated_maps() {
            for p in &paths {
                let local = normalize(p);
                let got = m.library_path_for(p);
                let candidates = m.reverse(p);
                if candidates.is_empty() {
                    assert_eq!(got.path, local, "map `{m}`: {p:?}");
                    assert_eq!(got.pair_index, None, "map `{m}`: {p:?}");
                    continue;
                }
                assert!(
                    candidates.contains(&got.path),
                    "map `{m}`: {p:?} stored {:?}, reverse {candidates:?}",
                    got.path
                );
                assert_eq!(m.apply(&got.path), local, "map `{m}`: {p:?}");
                if let Some(at) = got.pair_index {
                    {
                        let mapped = m.map_path(&got.path).unwrap();
                        assert_eq!(mapped.pair, at, "map `{m}`: {p:?}");
                        // No other candidate came from a pair with a longer `to`.
                        let (_, to) = m.pairs().nth(at).unwrap();
                        for q in &candidates {
                            if let Some(other) = m.map_path(q) {
                                let (_, other_to) = m.pairs().nth(other.pair).unwrap();
                                assert!(
                                    normalize(other_to).len() <= normalize(to).len(),
                                    "map `{m}`: {p:?}: {q:?} has a longer `to`"
                                );
                            }
                        }
                    }
                } else {
                    assert_eq!(got.path, local, "map `{m}`: {p:?}");
                    assert!(
                        candidates.iter().all(|q| m.map_path(q).is_none()),
                        "map `{m}`: {p:?}: a pair candidate was passed over"
                    );
                }
                if m.is_empty() {
                    assert_eq!((got.path.as_str(), got.pair_index), (local.as_str(), None));
                }
            }
        }
    }

    /// A path no pair covers is only read with `/` for `\`, as `0.2.0` did;
    /// a path a pair covers comes out in normal form.
    #[test]
    fn apply_leaves_an_uncovered_path_as_0_2_0_did() {
        let paths = enumerated_paths();
        for m in enumerated_maps() {
            for q in &paths {
                match m.map_path(q) {
                    None => assert_eq!(m.apply(q), q.replace('\\', "/"), "map `{m}`: {q:?}"),
                    Some(mapped) => {
                        assert_eq!(m.apply(q), mapped.path, "map `{m}`: {q:?}");
                        assert_eq!(normalize(&mapped.path), mapped.path, "map `{m}`: {q:?}");
                        assert!(!mapped.path.is_empty(), "map `{m}`: {q:?}");
                        assert!(m.covers_local(&mapped.path), "map `{m}`: {q:?}");
                        // `pair` names the pair, as `pairs()` counts: its
                        // `from` covers the path, and the local path is its
                        // `to` with the same rest.
                        let (from, to) = m.pairs().nth(mapped.pair).unwrap();
                        let path = normalize(q);
                        let rest = below(&normalize(from), &path);
                        assert!(rest.is_some(), "map `{m}`: {q:?} pair {}", mapped.pair);
                        assert_eq!(
                            below(&normalize(to), &mapped.path),
                            rest,
                            "map `{m}`: {q:?} pair {}",
                            mapped.pair
                        );
                    }
                }
            }
        }
    }

    /// True when `0.2.0` and this release must agree on `apply(path)`: an
    /// ordinary path through an ordinary map. Everything this excludes is a
    /// change `docs/library.md` records.
    fn ordinary(m: &PathMap, path: &str) -> bool {
        // A side in normal form, or that plus one trailing slash.
        let tidy = |side: &str| {
            let trimmed = side.strip_suffix('/').unwrap_or(side);
            !trimmed.is_empty() && normalize(side) == trimmed
        };
        let pairs: Vec<(&str, &str)> = m.pairs().collect();
        // The path: not empty, not the root, and already in normal form.
        !path.is_empty()
            && path != "/"
            && normalize(path) == path
            // The pairs: tidy, and no `to` that is the root itself.
            && pairs.iter().all(|(from, to)| (*from == "/" || tidy(from)) && tidy(to))
            // The tie rule: no two pairs whose `from` differ only by a
            // trailing slash.
            && pairs.iter().all(|(a, _)| {
                pairs.iter().all(|(b, _)| normalize(a) != normalize(b) || a == b)
            })
    }

    #[test]
    fn apply_agrees_with_0_2_0_on_ordinary_paths_and_maps() {
        let paths = enumerated_paths();
        let mut compared = 0_usize;
        let mut mapped = 0_usize;
        for m in enumerated_maps() {
            for q in paths.iter().filter(|q| ordinary(&m, q)) {
                assert_eq!(m.apply(q), apply_0_2_0(&m, q), "map `{m}`: {q:?}");
                compared += 1;
                mapped += usize::from(m.map_path(q).is_some());
            }
        }
        // The filter leaves a real set, mapped paths among them.
        assert!(compared > 10_000, "{compared}");
        assert!(mapped > 1_000, "{mapped}");
    }

    /// Each recorded difference from `0.2.0`, once, by example.
    #[test]
    fn where_apply_differs_from_0_2_0() {
        let differs = |spec: &str, path: &str, before: &str, now: &str| {
            let m = map(spec);
            assert_eq!(apply_0_2_0(&m, path), before, "0.2.0: `{spec}` on {path:?}");
            assert_eq!(m.apply(path), now, "now: `{spec}` on {path:?}");
        };
        // A mapped path is normalised.
        differs("/a=/x", "/a//b/1", "/x//b/1", "/x/b/1");
        differs("/a=/x", "/a/./1", "/x/./1", "/x/1");
        differs("/a=/x", "/a/b/", "/x/b/", "/x/b");
        // The match is made on the normal form.
        differs("/a=/x", "/a/../b/1", "/x/../b/1", "/a/../b/1");
        differs("/a=/x", "/b/../a/1", "/b/../a/1", "/x/1");
        differs("/a=/x", "//a/1", "//a/1", "/x/1");
        // An untidy pair is compared in normal form.
        differs("/a//b=/x", "/a/b/1", "/a/b/1", "/x/1");
        differs("/a=/x//y", "/a/1", "/x//y/1", "/x/y/1");
        // The tie rule.
        differs("/a/=/x;/a=/y", "/a/1", "/x/1", "/y/1");
        // The root as `to` is `/`, not the empty string.
        differs("/a=/", "/a", "", "/");
        // The root as `from` covers absolute paths, not the empty one.
        differs("/=/x", "", "/x", "");
        differs("/=/x", "/", "/x/", "/x");
        // A side that names no folder matches nothing.
        differs(".=/x", "./a", "/x/a", "./a");
        differs("/a=.", "/a/1", "./1", "/a/1");
    }
}
