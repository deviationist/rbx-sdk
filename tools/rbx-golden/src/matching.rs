//! Matching corpus files to library rows. Pure: the `reference` command (feature
//! `reference`) loads the rows; this module decides which row is which file.
#![cfg_attr(not(feature = "reference"), allow(dead_code))]

use std::collections::BTreeMap;

use crate::files::{CorpusEntry, ReferenceEntry};

/// One library row, as much of it as matching and scoring need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibRow {
    pub content_id: String,
    /// The full file path the library stores.
    pub folder_path: String,
    pub file_name: String,
    pub file_size: u64,
    pub bpm_x100: Option<u32>,
    pub key: Option<String>,
}

/// `RBX_GOLDEN_PATH_MAP`: `;`-separated `from=to` pairs, a library path prefix
/// and the local prefix it maps to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PathMap(Vec<(String, String)>);

fn norm(s: &str) -> String {
    s.replace('\\', "/")
}

fn trim_slash(s: &str) -> &str {
    s.strip_suffix('/').unwrap_or(s)
}

impl PathMap {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut pairs = Vec::new();
        for part in spec.split(';').map(str::trim).filter(|p| !p.is_empty()) {
            let (from, to) = part
                .split_once('=')
                .ok_or_else(|| format!("RBX_GOLDEN_PATH_MAP: `{part}` is not from=to"))?;
            if from.trim().is_empty() || to.trim().is_empty() {
                return Err(format!("RBX_GOLDEN_PATH_MAP: `{part}` has an empty side"));
            }
            pairs.push((norm(from.trim()), norm(to.trim())));
        }
        Ok(Self(pairs))
    }

    /// Rewrites a library path through the longest pair whose `from` is a
    /// prefix on a folder boundary (`/a/b` matches `/a/b/c`, not `/a/bc`). A
    /// path no pair matches is returned unchanged.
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

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Which rule matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    ContentId,
    PathMap,
    NameSize,
}

impl Rule {
    fn as_str(self) -> &'static str {
        match self {
            Rule::ContentId => "content_id",
            Rule::PathMap => "path_map",
            Rule::NameSize => "name_size",
        }
    }
}

/// Matches one corpus entry. `local_path` is the file's path on this machine.
/// Order: `content_id` if set (no fallback when it names nothing); else the
/// path-map rewrite equals `local_path`; else file name and file size.
/// Several rows for one rule is ambiguous and is reported, not guessed.
pub fn match_entry<'a>(
    entry: &CorpusEntry,
    local_path: &str,
    rows: &'a [LibRow],
    map: &PathMap,
) -> Result<(&'a LibRow, Rule), String> {
    let pick = |hits: Vec<&'a LibRow>, rule: Rule| -> Option<Result<(&'a LibRow, Rule), String>> {
        match hits.len() {
            0 => None,
            1 => Some(Ok((hits[0], rule))),
            n => Some(Err(format!(
                "ambiguous: {n} library rows match by {}",
                rule.as_str()
            ))),
        }
    };
    if let Some(id) = &entry.content_id {
        let hits = rows.iter().filter(|r| &r.content_id == id).collect();
        return pick(hits, Rule::ContentId)
            .unwrap_or_else(|| Err(format!("missing: content_id {id} is not in the library")));
    }
    let local = norm(local_path);
    let hits = rows
        .iter()
        .filter(|r| map.apply(&r.folder_path) == local)
        .collect();
    if let Some(done) = pick(hits, Rule::PathMap) {
        return done;
    }
    let name = base_name(&entry.path);
    let hits = rows
        .iter()
        .filter(|r| r.file_name == name && r.file_size == entry.size)
        .collect();
    pick(hits, Rule::NameSize).unwrap_or_else(|| Err("missing: no library row matched".to_string()))
}

/// `reference.json` entries for the whole corpus.
pub fn match_corpus(
    entries: &[CorpusEntry],
    local_path: impl Fn(&str) -> String,
    rows: &[LibRow],
    map: &PathMap,
) -> BTreeMap<String, ReferenceEntry> {
    entries
        .iter()
        .map(|e| {
            let value = match match_entry(e, &local_path(&e.path), rows, map) {
                Ok((row, rule)) => ReferenceEntry::Matched {
                    content_id: row.content_id.clone(),
                    matched_by: rule.as_str().to_string(),
                    bpm_x100: row.bpm_x100,
                    key: row.key.clone(),
                },
                Err(why) => ReferenceEntry::Unmatched { unmatched: why },
            };
            (e.path.clone(), value)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn row(id: &str, path: &str, size: u64) -> LibRow {
        LibRow {
            content_id: id.into(),
            folder_path: path.into(),
            file_name: base_name(path).into(),
            file_size: size,
            bpm_x100: Some(12800),
            key: Some("Am".into()),
        }
    }

    fn entry(path: &str, size: u64, id: Option<&str>) -> CorpusEntry {
        CorpusEntry {
            path: path.into(),
            size,
            mtime_ns: 0,
            content_id: id.map(Into::into),
        }
    }

    fn matched(
        e: &CorpusEntry,
        local: &str,
        rows: &[LibRow],
        map: &PathMap,
    ) -> Result<(String, &'static str), String> {
        match_entry(e, local, rows, map).map(|(r, rule)| (r.content_id.clone(), rule.as_str()))
    }

    #[test]
    fn path_map_several_pairs_longest_prefix_and_boundary() {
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
    fn path_map_rejects_malformed_pairs() {
        assert!(PathMap::parse("nope").is_err());
        assert!(PathMap::parse("=/x").is_err());
        assert!(PathMap::parse("/x=").is_err());
        assert_eq!(PathMap::parse("").unwrap(), PathMap::default());
    }

    #[test]
    fn content_id_wins_over_path_and_name() {
        let rows = [row("1", "/lib/a.mp3", 5), row("2", "/lib/b.mp3", 5)];
        let map = PathMap::parse("/lib=/audio").unwrap();
        // Path and name both point at row 1; the override says row 2.
        let e = entry("a.mp3", 5, Some("2"));
        assert_eq!(
            matched(&e, "/audio/a.mp3", &rows, &map).unwrap(),
            ("2".into(), "content_id")
        );
        // An override that names nothing is missing; it does not fall back.
        let e = entry("a.mp3", 5, Some("99"));
        let err = matched(&e, "/audio/a.mp3", &rows, &map).unwrap_err();
        assert!(err.starts_with("missing"), "{err}");
    }

    #[test]
    fn path_map_matches_and_name_size_backs_it_up() {
        let rows = [row("1", "/lib/x/a.mp3", 5), row("2", "/lib/y/a.mp3", 7)];
        let map = PathMap::parse("/lib=/audio").unwrap();
        let e = entry("y/a.mp3", 7, None);
        assert_eq!(
            matched(&e, "/audio/y/a.mp3", &rows, &map).unwrap(),
            ("2".into(), "path_map")
        );
        // No map: the same name is told apart by size.
        let e = entry("whatever/a.mp3", 7, None);
        assert_eq!(
            matched(&e, "/audio/whatever/a.mp3", &rows, &PathMap::default()).unwrap(),
            ("2".into(), "name_size")
        );
    }

    #[test]
    fn ambiguous_and_missing_are_listed_not_guessed() {
        let rows = [row("1", "/lib/x/a.mp3", 5), row("2", "/lib/y/a.mp3", 5)];
        let e = entry("a.mp3", 5, None);
        let err = matched(&e, "/audio/a.mp3", &rows, &PathMap::default()).unwrap_err();
        assert!(err.starts_with("ambiguous: 2"), "{err}");
        let e = entry("a.mp3", 6, None);
        let err = matched(&e, "/audio/a.mp3", &rows, &PathMap::default()).unwrap_err();
        assert!(err.starts_with("missing"), "{err}");
        // Two rows with the same mapped path are ambiguous by path map.
        let rows = [row("1", "/lib/a.mp3", 5), row("2", "/lib/a.mp3", 6)];
        let map = PathMap::parse("/lib=/audio").unwrap();
        let err = matched(&entry("a.mp3", 5, None), "/audio/a.mp3", &rows, &map).unwrap_err();
        assert!(err.contains("path_map"), "{err}");
    }

    #[test]
    fn corpus_matching_keeps_values_and_reasons() {
        let rows = [LibRow {
            bpm_x100: None,
            key: None,
            ..row("1", "/lib/a.mp3", 5)
        }];
        let entries = [entry("a.mp3", 5, None), entry("b.mp3", 5, None)];
        let out = match_corpus(
            &entries,
            |p| format!("/audio/{p}"),
            &rows,
            &PathMap::default(),
        );
        assert_eq!(
            out["a.mp3"],
            ReferenceEntry::Matched {
                content_id: "1".into(),
                matched_by: "name_size".into(),
                bpm_x100: None,
                key: None
            }
        );
        assert!(matches!(&out["b.mp3"], ReferenceEntry::Unmatched { .. }));
    }
}
