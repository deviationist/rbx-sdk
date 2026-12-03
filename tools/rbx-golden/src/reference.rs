//! `reference` (feature `reference`): what a library copy says about the corpus.
//!
//! The given `master.db` is only ever read as bytes. The library is opened on
//! this tool's own temp copy, because a read-only open of a database with a hot
//! journal escalates to a read-write recovery open, and that must never reach
//! a file we were handed.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::args::{self, Args};
use crate::corpus;
use crate::files::{CorpusEntry, Reference, ReferenceEntry};
use crate::fsutil;
use crate::matching::{match_corpus, LibRow, PathMap};

/// A private temp folder, removed when dropped.
struct TempCopy(PathBuf);

impl TempCopy {
    fn create() -> Result<Self, String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "rbx-golden-reference-{}-{nanos}",
            std::process::id()
        ));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&dir)
            .map_err(|e| format!("cannot create temp folder {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Copies one file and makes the copy owner-read-write (0600) whatever the
/// source's permission bits: a read-only source would give a read-only copy,
/// and a recovery open on it would fail.
fn copy_private(from: &Path, to: &Path) -> Result<(), String> {
    fs::copy(from, to).map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(to, fs::Permissions::from_mode(0o600)).map_err(|e| {
            format!(
                "cannot set permissions on the copy of {}: {e}",
                from.display()
            )
        })?;
    }
    Ok(())
}

/// Copies `source` and any `-wal`, `-shm` and `-journal` beside it into `dest`
/// as `master.db` (and its companions); returns the copy's path.
fn copy_library(source: &Path, dest: &Path) -> Result<PathBuf, String> {
    let target = dest.join("master.db");
    copy_private(source, &target)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut from = OsString::from(source.as_os_str());
        from.push(suffix);
        let from = PathBuf::from(from);
        if from.is_file() {
            let mut to = OsString::from(target.as_os_str());
            to.push(suffix);
            copy_private(&from, Path::new(&to))?;
        }
    }
    Ok(target)
}

/// Refuses the installed library. `installed` is what `rbl_db::detect()` found
/// (`None` when it found nothing, which is the normal case on a machine
/// without Rekordbox).
fn refuse_installed(source: &Path, installed: Option<&Path>) -> Result<(), String> {
    let Some(installed) = installed else {
        return Ok(());
    };
    match (fs::canonicalize(source), fs::canonicalize(installed)) {
        (Ok(a), Ok(b)) if a == b => Err(format!(
            "{} is the installed library: pass a copy of master.db, never the live file",
            source.display()
        )),
        _ => Ok(()),
    }
}

/// Reads every library row from a copy of `source`, unlocked with `passphrase`.
fn load_rows(source: &Path, passphrase: &str) -> Result<Vec<LibRow>, String> {
    let temp = TempCopy::create()?;
    let copy = copy_library(source, &temp.0)?;
    let location = rbl_db::LibraryLocation {
        master_db: copy,
        share_root: temp.0.join("share"),
        passphrase: passphrase.to_string(),
        // Not the installed library: this is our own copy, and a recovery
        // open (if a hot journal needs one) is allowed on it.
        is_real_install: false,
    };
    let library = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly)
        .map_err(|e| format!("cannot open the library copy: {e}"))?;
    let (index, _stats) =
        rbl_index::load(&library).map_err(|e| format!("cannot read the library copy: {e}"))?;
    let mut rows = Vec::with_capacity(index.len());
    for row in 0..index.len() {
        let id = u32::try_from(row).map_err(|_| "library too large".to_string())?;
        let key = index.key_name(id);
        let bpm = index.bpm_x100.get(row).copied().filter(|b| *b > 0);
        rows.push(LibRow {
            content_id: index
                .ids
                .get(row)
                .map(ToString::to_string)
                .unwrap_or_default(),
            folder_path: index.folder_path.get(row).to_string(),
            file_name: index.file_name.get(row).to_string(),
            file_size: index.file_size.get(row).copied().unwrap_or(0),
            bpm_x100: bpm,
            key: (!key.is_empty()).then(|| key.to_string()),
        });
    }
    Ok(rows)
}

/// The reference entries for `corpus_entries`, from a copy of `source`.
fn build_entries(
    source: &Path,
    passphrase: &str,
    corpus_entries: &[CorpusEntry],
    local_path: impl Fn(&str) -> String,
    map: &PathMap,
) -> Result<BTreeMap<String, ReferenceEntry>, String> {
    let rows = load_rows(source, passphrase)?;
    Ok(match_corpus(corpus_entries, local_path, &rows, map))
}

pub fn run(_args: &Args) -> Result<u8, String> {
    let master = std::env::var_os("RBX_GOLDEN_MASTER_DB")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or("RBX_GOLDEN_MASTER_DB is not set")?;
    if !master.is_file() {
        return Err(format!(
            "RBX_GOLDEN_MASTER_DB is not a file: {}",
            master.display()
        ));
    }
    let installed = rbl_db::detect().ok().map(|l| l.master_db);
    refuse_installed(&master, installed.as_deref())?;
    let map = match std::env::var("RBX_GOLDEN_PATH_MAP") {
        Ok(spec) => PathMap::parse(&spec)?,
        Err(_) => PathMap::default(),
    };
    let root = args::audio_root()?;
    let golden = args::golden_dir();
    let corpus = corpus::load(&golden)?;
    let passphrase = rbl_db::key::derive_password(rbl_db::key::REKORDBOX_DP)
        .map_err(|e| format!("cannot derive the library passphrase: {e}"))?;
    let entries = build_entries(
        &master,
        &passphrase,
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
    let target = golden.join("reference.json");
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
    use rbl_db::fixture::{self, Shape, FIXTURE_PASSPHRASE};

    /// A throwaway library of 12 tracks (ids 10000..10011, files
    /// `/fixture/audio/trackNNN.mp3`, BPM 128.00 + NN/100) in which track 3 has
    /// the key `Am` and every track has `FileSize` `1000 + NN`.
    fn fixture_library(dir: &Path) -> PathBuf {
        let location = fixture::build(
            dir,
            Shape {
                tracks: 12,
                ..Shape::default()
            },
        )
        .unwrap();
        let lib = rbl_db::Library::open(location.clone(), rbl_db::OpenMode::ReadWrite).unwrap();
        lib.connection()
            .execute_batch(
                "UPDATE djmdContent SET FileSize = CAST(ID AS INTEGER) - 9000;
                 INSERT INTO djmdKey (ID, ScaleName, Seq, created_at, updated_at)
                   VALUES ('1', 'Am', 1, '2026-01-01', '2026-01-01');
                 UPDATE djmdContent SET KeyID = '1' WHERE ID = '10003';",
            )
            .unwrap();
        drop(lib);
        location.master_db
    }

    fn entry(path: &str, size: u64, id: Option<&str>) -> CorpusEntry {
        CorpusEntry {
            path: path.into(),
            size,
            mtime_ns: 0,
            content_id: id.map(Into::into),
        }
    }

    fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                let bytes = if p.is_file() {
                    fs::read(&p).unwrap()
                } else {
                    vec![]
                };
                (p, bytes)
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn matches_a_fixture_library_by_every_rule_and_leaves_the_source_alone() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path());
        let before = tree(dir.path());

        let map = PathMap::parse("/fixture/audio=/audio").unwrap();
        let entries = [
            // By content id (the path says nothing useful).
            entry("odd/name.mp3", 1, Some("10010")),
            // By the rewritten library path.
            entry("track005.mp3", 7, None),
            // By file name and size: the local path is somewhere else.
            entry("moved/track003.mp3", 1003, None),
            // Nothing matches.
            entry("gone.mp3", 1, None),
        ];
        let out = build_entries(
            &master,
            FIXTURE_PASSPHRASE,
            &entries,
            |rel| match rel {
                "track005.mp3" => "/audio/track005.mp3".into(),
                other => format!("/elsewhere/{other}"),
            },
            &map,
        )
        .unwrap();

        let ReferenceEntry::Matched {
            content_id,
            matched_by,
            bpm_x100,
            key,
        } = &out["odd/name.mp3"]
        else {
            panic!("{:?}", out["odd/name.mp3"]);
        };
        assert_eq!(
            (content_id.as_str(), matched_by.as_str()),
            ("10010", "content_id")
        );
        assert_eq!(*bpm_x100, Some(12810));
        assert_eq!(*key, None);

        let ReferenceEntry::Matched {
            content_id,
            matched_by,
            ..
        } = &out["track005.mp3"]
        else {
            panic!("{:?}", out["track005.mp3"]);
        };
        assert_eq!(
            (content_id.as_str(), matched_by.as_str()),
            ("10005", "path_map")
        );

        let ReferenceEntry::Matched {
            content_id,
            matched_by,
            bpm_x100,
            key,
        } = &out["moved/track003.mp3"]
        else {
            panic!("{:?}", out["moved/track003.mp3"]);
        };
        assert_eq!(
            (content_id.as_str(), matched_by.as_str()),
            ("10003", "name_size")
        );
        assert_eq!(*bpm_x100, Some(12803));
        assert_eq!(key.as_deref(), Some("Am"));

        assert!(matches!(&out["gone.mp3"], ReferenceEntry::Unmatched { .. }));

        // The source library and everything beside it are untouched.
        assert_eq!(tree(dir.path()), before);
    }

    #[test]
    fn a_wrong_passphrase_is_an_error_not_a_guess() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path());
        assert!(load_rows(&master, "not the passphrase").is_err());
    }

    #[test]
    fn the_temp_copy_is_removed() {
        let temp = TempCopy::create().unwrap();
        let path = temp.0.clone();
        assert!(path.is_dir());
        drop(temp);
        assert!(!path.exists());
    }

    #[test]
    fn copy_takes_companions_under_the_fixed_name() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::write(src.path().join("my copy.db"), b"db").unwrap();
        fs::write(src.path().join("my copy.db-wal"), b"wal").unwrap();
        fs::write(src.path().join("my copy.db-journal"), b"jr").unwrap();
        let out = copy_library(&src.path().join("my copy.db"), dst.path()).unwrap();
        assert_eq!(out, dst.path().join("master.db"));
        assert_eq!(fs::read(dst.path().join("master.db-wal")).unwrap(), b"wal");
        assert_eq!(
            fs::read(dst.path().join("master.db-journal")).unwrap(),
            b"jr"
        );
        assert!(!dst.path().join("master.db-shm").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_source_still_gives_a_writable_copy_and_opens() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path());
        fs::set_permissions(&master, fs::Permissions::from_mode(0o400)).unwrap();
        let rows = load_rows(&master, FIXTURE_PASSPHRASE).unwrap();
        assert_eq!(rows.len(), 12);
        let dst = tempfile::tempdir().unwrap();
        let copy = copy_library(&master, dst.path()).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&copy), 0o600);
        // The source is untouched.
        assert_eq!(mode(&master), 0o400);
    }

    #[test]
    fn the_installed_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("master.db");
        let b = dir.path().join("copy.db");
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();
        assert!(refuse_installed(&a, Some(&a)).is_err());
        assert!(refuse_installed(&a, Some(&dir.path().join("./master.db"))).is_err());
        assert!(refuse_installed(&b, Some(&a)).is_ok());
        assert!(refuse_installed(&a, None).is_ok());
    }
}
