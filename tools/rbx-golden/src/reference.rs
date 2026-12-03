//! `reference` (feature `reference`): what a library copy says about the corpus.
//!
//! The given `master.db` is only ever read as bytes: `rbx_sdk::LibraryCopy`
//! opens its own private copy and refuses the installed library.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rbx_sdk::{LibraryCopy, LibraryOptions, PathMap, TrackQuery};

use crate::args::{self, Args};
use crate::corpus;
use crate::files::{CorpusEntry, Reference, ReferenceEntry};
use crate::fsutil;
use crate::matching::{match_corpus, LibRow};
use crate::pathmap;

/// Every library row, from a copy of `source` (every track of the
/// collection, in one page).
fn load_rows(source: &Path, options: &LibraryOptions) -> Result<Vec<LibRow>, String> {
    let copy = LibraryCopy::open(source, options).map_err(|e| e.to_string())?;
    let page = copy
        .tracks(&TrackQuery {
            limit: None,
            ..TrackQuery::default()
        })
        .map_err(|e| format!("cannot read the library copy: {e}"))?;
    Ok(page
        .tracks
        .into_iter()
        .map(|t| LibRow {
            content_id: t.id,
            folder_path: t.library_path,
            file_name: t.file_name,
            file_size: t.file_size,
            bpm_x100: t.bpm_x100.filter(|b| *b > 0),
            key: t.key.filter(|k| !k.is_empty()),
        })
        .collect())
}

/// The reference entries for `corpus_entries`, from a copy of `source`.
fn build_entries(
    source: &Path,
    options: &LibraryOptions,
    corpus_entries: &[CorpusEntry],
    local_path: impl Fn(&str) -> String,
    map: &PathMap,
) -> Result<BTreeMap<String, ReferenceEntry>, String> {
    let rows = load_rows(source, options)?;
    Ok(match_corpus(corpus_entries, local_path, &rows, map))
}

pub fn run(_args: &Args) -> Result<u8, String> {
    let master = pathmap::master_db()?;
    let map = pathmap::from_env()?;
    let root = args::audio_root()?;
    let golden = args::golden_dir();
    let corpus = corpus::load(&golden)?;
    let options = LibraryOptions {
        path_map: map.clone(),
        passphrase: pathmap::passphrase(),
    };
    let entries = build_entries(
        &master,
        &options,
        &corpus.entries,
        |rel| {
            corpus::local_path(&root, rel)
                .to_string_lossy()
                .into_owned()
        },
        &map,
    )?;
    let matched = entries
        .values()
        .filter(|e| matches!(e, ReferenceEntry::Matched { .. }))
        .count();
    let doc = Reference {
        version: 1,
        created: fsutil::now_iso(),
        source: "master.db copy".into(),
        entries,
    };
    let target: PathBuf = golden.join("reference.json");
    fsutil::write_json(&target, &doc)?;
    println!(
        "reference: {matched} of {} corpus files matched -> {}",
        corpus.entries.len(),
        target.display()
    );
    for (path, entry) in &doc.entries {
        if let ReferenceEntry::Unmatched { unmatched } = entry {
            println!("  unmatched {path}: {unmatched}");
        }
    }
    Ok(crate::exit::OK)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::testlib;
    use rbx_sdk::testing::{fixture_library, LibrarySpec};

    fn entry(path: &str, size: u64, id: Option<&str>) -> CorpusEntry {
        CorpusEntry {
            path: path.into(),
            size,
            mtime_ns: 0,
            content_id: id.map(Into::into),
        }
    }

    #[test]
    fn matches_a_fixture_library_by_every_rule_and_leaves_the_source_alone() {
        if !testlib::ready("reference matching") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let spec = LibrarySpec::default();
        let master = fixture_library(dir.path(), &spec).unwrap();
        let before = testlib::tree(dir.path());
        let t = &spec.tracks;

        let map = PathMap::parse("/library-prefix/music=/audio").unwrap();
        let options = LibraryOptions {
            path_map: map.clone(),
            passphrase: Some(testlib::PASSPHRASE.into()),
        };
        let by_path = t[5].path.replace("/library-prefix/music", "/audio");
        let entries = [
            // By content id (the path says nothing useful).
            entry("odd/name.mp3", 1, Some(&t[10].id)),
            // By the rewritten library path.
            entry("by-path.mp3", 7, None),
            // By file name and size: the local path is somewhere else.
            entry(&format!("moved/{}", t[3].file_name()), t[3].file_size, None),
            // Nothing matches.
            entry("gone.mp3", 1, None),
        ];
        let out = build_entries(
            &master,
            &options,
            &entries,
            |rel| match rel {
                "by-path.mp3" => by_path.clone(),
                other => format!("/elsewhere/{other}"),
            },
            &map,
        )
        .unwrap();

        let ReferenceEntry::Matched {
            content_id,
            matched_by,
            bpm_x100,
            ..
        } = &out["odd/name.mp3"]
        else {
            panic!("{:?}", out["odd/name.mp3"]);
        };
        assert_eq!(
            (content_id.as_str(), matched_by.as_str()),
            (t[10].id.as_str(), "content_id")
        );
        assert_eq!(*bpm_x100, Some(t[10].bpm_x100));

        let ReferenceEntry::Matched {
            content_id,
            matched_by,
            ..
        } = &out["by-path.mp3"]
        else {
            panic!("{:?}", out["by-path.mp3"]);
        };
        assert_eq!(
            (content_id.as_str(), matched_by.as_str()),
            (t[5].id.as_str(), "path_map")
        );

        let moved = format!("moved/{}", t[3].file_name());
        let ReferenceEntry::Matched {
            content_id,
            matched_by,
            key,
            ..
        } = &out[&moved]
        else {
            panic!("{:?}", out[&moved]);
        };
        assert_eq!(
            (content_id.as_str(), matched_by.as_str()),
            (t[3].id.as_str(), "name_size")
        );
        assert_eq!(key, &t[3].key);

        assert!(matches!(&out["gone.mp3"], ReferenceEntry::Unmatched { .. }));

        // The source library and everything beside it are untouched.
        assert_eq!(testlib::tree(dir.path()), before);
    }

    #[test]
    fn a_wrong_passphrase_is_an_error_not_a_guess() {
        if !testlib::ready("reference passphrase") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let options = LibraryOptions {
            passphrase: Some("not the passphrase".into()),
            ..LibraryOptions::default()
        };
        assert!(load_rows(&master, &options).is_err());
    }

    #[test]
    fn rows_carry_the_fields_matching_needs() {
        if !testlib::ready("reference rows") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let spec = LibrarySpec::default();
        let master = fixture_library(dir.path(), &spec).unwrap();
        let options = LibraryOptions {
            passphrase: Some(testlib::PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        let rows = load_rows(&master, &options).unwrap();
        assert_eq!(rows.len(), spec.tracks.len());
        let first = &spec.tracks[0];
        let row = rows.iter().find(|r| r.content_id == first.id).unwrap();
        assert_eq!(row.folder_path, first.path);
        assert_eq!(row.file_name, first.file_name());
        assert_eq!(row.file_size, first.file_size);
    }
}
