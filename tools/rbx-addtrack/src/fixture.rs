//! `fixture`: a fixture library, the base of local end-to-end and
//! integration tests (`scripts/testcopy/make-fixture-base.sh`). Upstream's
//! fixture builder (`rbl_db::fixture::build`) in one of two shapes
//! (`--shape`): `empty` (the default: no tracks, no playlists, no history)
//! or `default`, upstream's own default shape (40 tracks, 3 playlists of 5
//! tracks, 2 history sessions of 5 plays each; the tracks name files that do
//! not exist). A `master.db` with the real schema, encrypted with upstream's
//! fixed fixture passphrase, not rekordbox's, so rekordbox cannot open it.
//! No personal data: nothing in it comes from a library.
//!
//! It writes only into the folder it is given, which must exist and be empty:
//!
//! - `master.db` and `share/` (upstream's builder);
//! - `share/PIONEER/USBANLZ/`, empty, as an add expects it;
//! - `fixture.passphrase`: the fixture passphrase, one line, for
//!   `--passphrase-file` (not a secret: it is upstream's fixed constant);
//! - `fixture.json`: how it was made (this tool's version, the SDK's, the
//!   upstream tag, the builder and its shape by name and number, the
//!   passphrase's name) and what it holds (`quick_check`, the counts, the
//!   rows of every table, the tracks' ids in order, which `edit.sh` picks
//!   its base track from).
//!
//! The builder always adds what every library has: `djmdProperty`, the
//! `agentRegistry` update counter, the eight stock colours, and one My Tag
//! category with two tags. Those rows are counted in `fixture.json`.

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rbl_db::fixture::{self, Shape};
use rbx_sdk::library::TableDump;
use rbx_sdk::{SDK_VERSION, UPSTREAM_TAG};
use serde_json::{json, Value};

use crate::{open, print, shown, NO, YES};

/// The record's file name, beside `master.db`.
pub const RECORD: &str = "fixture.json";
/// The passphrase file's name, beside `master.db`.
pub const PASSPHRASE_FILE: &str = "fixture.passphrase";
/// What the passphrase is, by name: never a secret.
const PASSPHRASE_NAME: &str = "rbl_db::fixture::FIXTURE_PASSPHRASE";

/// The `empty` shape: nothing but what the builder always adds.
const EMPTY: Shape = Shape {
    tracks: 0,
    playlists: 0,
    tracks_per_playlist: 0,
    history_sessions: 0,
    start_usn: 1000,
};

/// The shape of a `--shape` name: `empty`, or `default` (upstream's
/// `Shape::default()`); `None` for any other name.
pub fn shape(name: &str) -> Option<Shape> {
    match name {
        "empty" => Some(EMPTY),
        "default" => Some(Shape::default()),
        _ => None,
    }
}

/// The live tracks' ids, in numeric order (upstream's builder numbers them
/// from `track_id(0)`).
fn track_ids(tables: &[TableDump]) -> Vec<String> {
    let Some(content) = tables.iter().find(|t| t.name == "djmdContent") else {
        return Vec::new();
    };
    let at = |name: &str| content.columns.iter().position(|c| c == name);
    let (Some(id), deleted) = (at("ID"), at("rb_local_deleted")) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = content
        .rows
        .iter()
        .filter(|r| deleted.is_none_or(|d| crate::keys::live_value(r[d].as_deref())))
        .filter_map(|r| r[id].clone())
        .collect();
    ids.sort_by_key(|i| (i.len(), i.clone()));
    ids
}

/// The folder must be a plain folder (not a link) with nothing in it.
fn check_empty(dir: &Path) -> Result<(), String> {
    let meta =
        std::fs::symlink_metadata(dir).map_err(|e| format!("--dir {}: {e}", dir.display()))?;
    if !meta.is_dir() {
        return Err(format!(
            "--dir {} is not a folder (a link is not taken)",
            dir.display()
        ));
    }
    let mut entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    if entries.next().is_some() {
        return Err(format!("--dir {} is not empty", dir.display()));
    }
    Ok(())
}

/// One new file (never over another), mode 0600, synced.
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

pub fn run(dir: &Path, shape_name: &str) -> Result<u8, String> {
    let shape = shape(shape_name).ok_or_else(|| format!("no fixture shape `{shape_name}`"))?;
    check_empty(dir)?;
    let location = fixture::build(dir, shape)
        .map_err(|e| format!("the fixture builder failed in {}: {e}", dir.display()))?;
    // The share folder an add writes into, empty.
    let mut folder = location.share_root.clone();
    for name in ["PIONEER", "USBANLZ"] {
        folder.push(name);
        std::fs::create_dir(&folder)
            .map_err(|e| format!("cannot make {}: {e}", folder.display()))?;
    }

    // Read back through a private copy, as every other command reads.
    let library = open(&location.master_db, Some(fixture::FIXTURE_PASSPHRASE))?;
    let check = library
        .quick_check()
        .map_err(|e| format!("quick_check failed: {e}"))?;
    let info = library.info();
    let dumps = library
        .tables()
        .map_err(|e| format!("cannot read the tables: {e}"))?;
    let track_ids = track_ids(&dumps);
    let tables: BTreeMap<String, usize> =
        dumps.into_iter().map(|t| (t.name, t.rows.len())).collect();
    let ok = check == ["ok"] && info.tracks == shape.tracks && track_ids.len() == shape.tracks;

    let record = json!({
        "made_by": "rbx-addtrack fixture",
        "tool_version": env!("CARGO_PKG_VERSION"),
        "sdk_version": SDK_VERSION,
        "upstream_tag": UPSTREAM_TAG,
        "builder": "rbl_db::fixture::build",
        "shape": {
            "name": shape_name,
            "tracks": shape.tracks,
            "playlists": shape.playlists,
            "tracks_per_playlist": shape.tracks_per_playlist,
            "history_sessions": shape.history_sessions,
            "start_usn": shape.start_usn,
        },
        "passphrase": PASSPHRASE_NAME,
        "passphrase_file": PASSPHRASE_FILE,
        "quick_check": check,
        "counts": {
            "tracks": info.tracks,
            "playlists": info.playlists,
            "folders": info.folders,
            "smart_playlists": info.smart_playlists,
            "histories": info.histories,
            "table_rows": tables,
        },
        "track_ids": track_ids,
    });
    if ok {
        write_new(
            &dir.join(PASSPHRASE_FILE),
            format!("{}\n", fixture::FIXTURE_PASSPHRASE).as_bytes(),
        )?;
        let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
        write_new(&dir.join(RECORD), format!("{text}\n").as_bytes())?;
    }
    let mut shown_record = record;
    if let Value::Object(map) = &mut shown_record {
        map.insert("dir".into(), json!(shown(dir)));
        map.insert("ok".into(), json!(ok));
    }
    print(&shown_record);
    Ok(if ok { YES } else { NO })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_library_with_its_record_and_passphrase() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("f");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(run(&dir, "empty").unwrap(), YES);
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, [RECORD, PASSPHRASE_FILE, "master.db", "share"]);
        assert_eq!(
            std::fs::read_dir(dir.join("share/PIONEER/USBANLZ"))
                .unwrap()
                .count(),
            0
        );
        let record: Value =
            serde_json::from_slice(&std::fs::read(dir.join(RECORD)).unwrap()).unwrap();
        assert_eq!(record["shape"]["name"], "empty");
        assert_eq!(record["counts"]["tracks"], 0);
        assert_eq!(record["counts"]["table_rows"]["djmdContent"], 0);
        assert_eq!(record["track_ids"], json!([]));
        assert_eq!(record["upstream_tag"], UPSTREAM_TAG);
        assert_eq!(record["passphrase"], PASSPHRASE_NAME);
        assert_eq!(
            std::fs::read_to_string(dir.join(PASSPHRASE_FILE)).unwrap(),
            format!("{}\n", fixture::FIXTURE_PASSPHRASE)
        );
        // The passphrase file opens it, as --passphrase-file reads it.
        let library = open(&dir.join("master.db"), Some(fixture::FIXTURE_PASSPHRASE)).unwrap();
        assert_eq!(library.info().tracks, 0);
    }

    #[test]
    fn only_an_empty_plain_folder_is_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let full = tmp.path().join("full");
        std::fs::create_dir(&full).unwrap();
        std::fs::write(full.join("x"), b"x").unwrap();
        assert!(run(&full, "empty").unwrap_err().contains("is not empty"));
        assert!(run(&tmp.path().join("missing"), "empty").is_err());
        let link = tmp.path().join("link");
        let empty = tmp.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        std::os::unix::fs::symlink(&empty, &link).unwrap();
        assert!(run(&link, "empty").unwrap_err().contains("not a folder"));
        assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
        assert!(run(&empty, "big").unwrap_err().contains("no fixture shape"));
        assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);
    }

    #[test]
    fn the_default_shape_is_upstreams() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("f");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(run(&dir, "default").unwrap(), YES);
        let record: Value =
            serde_json::from_slice(&std::fs::read(dir.join(RECORD)).unwrap()).unwrap();
        let want = Shape::default();
        assert_eq!(record["shape"]["name"], "default");
        assert_eq!(record["shape"]["tracks"], want.tracks);
        assert_eq!(record["shape"]["playlists"], want.playlists);
        assert_eq!(record["counts"]["tracks"], want.tracks);
        assert_eq!(record["counts"]["playlists"], want.playlists);
        assert_eq!(
            record["counts"]["table_rows"]["djmdSongPlaylist"],
            want.playlists * want.tracks_per_playlist
        );
        assert_eq!(
            record["counts"]["table_rows"]["djmdSongHistory"],
            want.history_sessions * want.tracks_per_playlist
        );
        let ids: Vec<String> = (0..want.tracks).map(fixture::track_id).collect();
        assert_eq!(record["track_ids"], json!(ids));
        let library = open(&dir.join("master.db"), Some(fixture::FIXTURE_PASSPHRASE)).unwrap();
        assert_eq!(library.info().tracks, want.tracks);
        assert_eq!(library.track(&ids[0]).unwrap().summary.title, "Track 000");
    }
}
