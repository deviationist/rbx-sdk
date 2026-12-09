//! Shared by the edit tests (`edit_*.rs`): a fixture library laid out as an
//! add expects it, generated audio, the write calls with the process check
//! stood in for, and the checks every test makes. Only temp folders are
//! touched.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{
    click_track, fixture_library, with_apps_running, write_wav_16, LibrarySpec, FIXTURE_PASSPHRASE,
};
use rbx_sdk::{
    AccessMode, AddFailure, AddOutcome, AddRefusal, AddTrackOptions, Added, DeleteFailure,
    DeleteOutcome, DeleteRefusal, DeleteTracksOptions, Deleted, EditFailure, EditField,
    EditOutcome, EditRefusal, EditTrackOptions, Edited, FieldEdit, LibraryCopy, LibraryOptions,
    PathMap,
};
use rbx_sdk::{CueChange, CueEdited, CueFailure, CueOutcome, CueRefusal, EditCueOptions};
use rbx_sdk::{
    EditPlaylistOptions, NewPlaylistKind, PlaylistChange, PlaylistEdited, PlaylistFailure,
    PlaylistOutcome, PlaylistRefusal,
};

/// A fixture library as an add takes it: `<root>/library/master.db` with
/// `<root>/library/share/PIONEER/USBANLZ`, and an audio folder beside it.
pub struct Lib {
    pub root: tempfile::TempDir,
    pub master: PathBuf,
    pub share: PathBuf,
    pub audio: PathBuf,
}

pub fn library(spec: &LibrarySpec) -> Lib {
    library_in(tempfile::tempdir().unwrap(), spec)
}

pub fn library_in(root: tempfile::TempDir, spec: &LibrarySpec) -> Lib {
    let folder = root.path().join("library");
    fs::create_dir(&folder).unwrap();
    let master = fixture_library(&folder, spec).unwrap();
    let share = folder.join("share");
    fs::create_dir_all(share.join("PIONEER/USBANLZ")).unwrap();
    let audio = root.path().join("audio");
    fs::create_dir(&audio).unwrap();
    Lib {
        root,
        master,
        share,
        audio,
    }
}

impl Lib {
    pub fn folder(&self) -> PathBuf {
        self.master.parent().unwrap().to_path_buf()
    }

    /// A fresh private copy of the library, as the read-back opens it.
    pub fn copy(&self) -> LibraryCopy {
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        LibraryCopy::open(&self.master, &options).unwrap()
    }

    /// Every file under the library's folder, with its bytes.
    pub fn state(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        files_under(&self.folder())
    }
}

/// Every file under `dir` (recursively) with its bytes; folders as empty
/// entries ending in `/`.
pub fn files_under(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                out.insert(path.join(""), Vec::new());
                stack.push(path);
            } else {
                out.insert(path.clone(), fs::read(&path).unwrap_or_default());
            }
        }
    }
    out
}

/// `rbx_sdk::add_track` with the SDK's process check (the write checks'
/// second tier) answering "nothing running", so a machine where rekordbox,
/// its agent or rbxport runs gives the same answers. The write checks' own
/// tests (`write_checks.rs`, `write_checks_apps.rs`) name the programs.
pub fn add_track(master: &Path, local: &Path, options: &AddTrackOptions) -> AddOutcome {
    with_apps_running(&[], || rbx_sdk::add_track(master, local, options))
}

/// `rbx_sdk::edit_track`, nothing running (as [`add_track`]).
pub fn edit_track(
    master: &Path,
    id: &str,
    edit: &FieldEdit,
    options: &EditTrackOptions,
) -> EditOutcome {
    with_apps_running(&[], || rbx_sdk::edit_track(master, id, edit, options))
}

/// `rbx_sdk::delete_tracks`, nothing running (as [`add_track`]).
pub fn delete_tracks(
    master: &Path,
    ids: &[String],
    options: &DeleteTracksOptions,
) -> DeleteOutcome {
    with_apps_running(&[], || rbx_sdk::delete_tracks(master, ids, options))
}

/// Granted options with the fixture passphrase and an optional map.
pub fn granted(map: Option<&str>) -> AddTrackOptions {
    AddTrackOptions {
        access: AccessMode::ReadWrite,
        path_map: map.map(|spec| PathMap::parse(spec).unwrap()),
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        ..AddTrackOptions::default()
    }
}

/// The same, adding the row alone.
pub fn row_only(map: Option<&str>) -> AddTrackOptions {
    AddTrackOptions {
        analysis_files: false,
        ..granted(map)
    }
}

/// A mono 16-bit WAV of `samples` at 44.1 kHz; parent folders made.
pub fn wav(path: &Path, samples: &[f32]) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    write_wav_16(path, 44_100, 1, samples).unwrap();
    path.to_path_buf()
}

/// A click track at `bpm`, `secs` long.
pub fn click_wav(path: &Path, bpm: f64, secs: f64) -> PathBuf {
    wav(path, &click_track(bpm, secs, 44_100))
}

/// A click track with an A minor chord under it (A, C, E with harmonics):
/// a grid and a key.
pub fn click_a_minor_wav(path: &Path, bpm: f64, secs: f64) -> PathBuf {
    wav(path, &click_a_minor_samples(bpm, secs))
}

/// A 16-bit mono AIFF at 44.1 kHz (`FORM`/`AIFF`, `COMM`, `SSND`).
pub fn aiff_bytes(samples: &[f32]) -> Vec<u8> {
    let frames = u32::try_from(samples.len()).unwrap();
    let mut ssnd = Vec::with_capacity(8 + samples.len() * 2);
    ssnd.extend_from_slice(&0_u32.to_be_bytes()); // offset
    ssnd.extend_from_slice(&0_u32.to_be_bytes()); // block size
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32768.0).clamp(-32768.0, 32767.0) as i16;
        ssnd.extend_from_slice(&v.to_be_bytes());
    }
    let mut comm = Vec::with_capacity(18);
    comm.extend_from_slice(&1_u16.to_be_bytes()); // channels
    comm.extend_from_slice(&frames.to_be_bytes());
    comm.extend_from_slice(&16_u16.to_be_bytes()); // bits
                                                   // 44,100 as an 80-bit IEEE extended float.
    comm.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
    let mut body = b"AIFF".to_vec();
    for (id, chunk) in [(b"COMM", &comm), (b"SSND", &ssnd)] {
        body.extend_from_slice(id);
        body.extend_from_slice(&u32::try_from(chunk.len()).unwrap().to_be_bytes());
        body.extend_from_slice(chunk);
    }
    let mut out = b"FORM".to_vec();
    out.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// The samples of [`click_a_minor_wav`].
pub fn click_a_minor_samples(bpm: f64, secs: f64) -> Vec<f32> {
    let rate = 44_100_u32;
    let clicks = click_track(bpm, secs, rate);
    let freqs = [220.0_f32, 261.63, 329.63];
    let partials: Vec<(f32, f32)> = freqs
        .iter()
        .flat_map(|f| (1..=4_u8).map(move |h| (f * f32::from(h), 1.0 / f32::from(h))))
        .collect();
    let gain = 0.3 / partials.iter().map(|p| p.1).sum::<f32>();
    clicks
        .iter()
        .enumerate()
        .map(|(i, click)| {
            let t = i as f32 / rate as f32;
            let chord: f32 = partials
                .iter()
                .map(|(f, w)| w * (std::f32::consts::TAU * f * t).sin())
                .sum();
            0.6 * click + chord * gain
        })
        .collect()
}

pub fn added(outcome: AddOutcome) -> Added {
    match outcome {
        AddOutcome::Added(a) => a,
        other => panic!("expected added, got {other:#?}"),
    }
}

pub fn refused(outcome: AddOutcome) -> AddRefusal {
    match outcome {
        AddOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

pub fn failed(outcome: AddOutcome) -> AddFailure {
    match outcome {
        AddOutcome::Failed(f) => f,
        other => panic!("expected failed, got {other:#?}"),
    }
}

/// Granted edit options with the fixture passphrase and an optional map.
pub fn edit_granted(map: Option<&str>) -> EditTrackOptions {
    EditTrackOptions {
        access: AccessMode::ReadWrite,
        path_map: map.map(|spec| PathMap::parse(spec).unwrap()),
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        ..EditTrackOptions::default()
    }
}

/// One field and its value.
pub fn set(field: EditField, value: &str) -> FieldEdit {
    FieldEdit {
        field,
        value: value.into(),
    }
}

pub fn edited(outcome: EditOutcome) -> Edited {
    match outcome {
        EditOutcome::Edited(e) => e,
        other => panic!("expected edited, got {other:#?}"),
    }
}

pub fn edit_refused(outcome: EditOutcome) -> EditRefusal {
    match outcome {
        EditOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

pub fn edit_failed(outcome: EditOutcome) -> EditFailure {
    match outcome {
        EditOutcome::Failed(f) => f,
        other => panic!("expected failed, got {other:#?}"),
    }
}

/// `rbx_sdk::edit_my_tags`, nothing running (as [`add_track`]).
pub fn edit_my_tags(
    master: &Path,
    id: &str,
    edit: &rbx_sdk::MyTagEdit,
    options: &EditTrackOptions,
) -> rbx_sdk::MyTagsOutcome {
    with_apps_running(&[], || rbx_sdk::edit_my_tags(master, id, edit, options))
}

/// A My Tag edit: the operation and the tag ids.
pub fn tag_edit(op: rbx_sdk::MyTagOp, tags: &[&str]) -> rbx_sdk::MyTagEdit {
    rbx_sdk::MyTagEdit {
        op,
        tags: tags.iter().map(ToString::to_string).collect(),
    }
}

pub fn tags_edited(outcome: rbx_sdk::MyTagsOutcome) -> rbx_sdk::MyTagsEdited {
    match outcome {
        rbx_sdk::MyTagsOutcome::Edited(e) => e,
        other => panic!("expected edited, got {other:#?}"),
    }
}

pub fn tags_refused(outcome: rbx_sdk::MyTagsOutcome) -> rbx_sdk::MyTagsRefusal {
    match outcome {
        rbx_sdk::MyTagsOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

/// `rbx_sdk::reload_tags`, nothing running (as [`add_track`]).
pub fn reload_tags(master: &Path, id: &str, options: &EditTrackOptions) -> rbx_sdk::ReloadOutcome {
    with_apps_running(&[], || rbx_sdk::reload_tags(master, id, options))
}

pub fn reloaded(outcome: rbx_sdk::ReloadOutcome) -> rbx_sdk::Reloaded {
    match outcome {
        rbx_sdk::ReloadOutcome::Reloaded(r) => r,
        other => panic!("expected reloaded, got {other:#?}"),
    }
}

pub fn reload_refused(outcome: rbx_sdk::ReloadOutcome) -> rbx_sdk::ReloadRefusal {
    match outcome {
        rbx_sdk::ReloadOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

pub fn reload_failed(outcome: rbx_sdk::ReloadOutcome) -> rbx_sdk::ReloadFailure {
    match outcome {
        rbx_sdk::ReloadOutcome::Failed(f) => f,
        other => panic!("expected failed, got {other:#?}"),
    }
}

/// An AIFF in the library's audio folder (generated, in the test's temp
/// folder), tagged with `fields` and an optional front cover through
/// lofty, independently of the SDK.
pub fn tagged_aiff(
    lib: &Lib,
    name: &str,
    fields: &[(rbx_sdk::TagField, &str)],
    picture: Option<&[u8]>,
) -> PathBuf {
    tagged_audio(lib, rbx_sdk::testing::Fixture::Aiff, name, fields, picture)
}

/// [`tagged_aiff`] of any committed fixture (`name` with its extension).
pub fn tagged_audio(
    lib: &Lib,
    fixture: rbx_sdk::testing::Fixture,
    name: &str,
    fields: &[(rbx_sdk::TagField, &str)],
    picture: Option<&[u8]>,
) -> PathBuf {
    let path = rbx_sdk::testing::audio_fixture(&lib.audio, fixture, name).unwrap();
    rbx_sdk::testing::tag_with_lofty(&path, fields, picture).unwrap();
    path
}

/// Points the track `id`'s stored path at `file` (a test's own setup,
/// through [`raw_sql`]): the path upstream's reload reads.
pub fn point_at(lib: &Lib, id: &str, file: &Path) {
    let path = file.to_string_lossy().replace('\'', "''");
    raw_sql(
        lib,
        &format!("UPDATE djmdContent SET FolderPath = '{path}' WHERE ID = '{id}';"),
    );
}

/// Granted delete options with the fixture passphrase and an optional map.
pub fn delete_granted(map: Option<&str>) -> DeleteTracksOptions {
    DeleteTracksOptions {
        access: AccessMode::ReadWrite,
        path_map: map.map(|spec| PathMap::parse(spec).unwrap()),
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        ..DeleteTracksOptions::default()
    }
}

/// Ids as the delete takes them.
pub fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

pub fn deleted(outcome: DeleteOutcome) -> Deleted {
    match outcome {
        DeleteOutcome::Deleted(d) => d,
        other => panic!("expected deleted, got {other:#?}"),
    }
}

pub fn delete_refused(outcome: DeleteOutcome) -> DeleteRefusal {
    match outcome {
        DeleteOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

pub fn delete_failed(outcome: DeleteOutcome) -> DeleteFailure {
    match outcome {
        DeleteOutcome::Failed(f) => f,
        other => panic!("expected failed, got {other:#?}"),
    }
}

/// `rbx_sdk::edit_playlist`, nothing running (as [`add_track`]).
pub fn edit_playlist(
    master: &Path,
    change: &PlaylistChange,
    options: &EditPlaylistOptions,
) -> PlaylistOutcome {
    with_apps_running(&[], || rbx_sdk::edit_playlist(master, change, options))
}

/// Granted playlist-edit options with the fixture passphrase.
pub fn playlist_granted() -> EditPlaylistOptions {
    EditPlaylistOptions {
        access: AccessMode::ReadWrite,
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        ..EditPlaylistOptions::default()
    }
}

/// A create of `kind` named `name` under `parent` (`None`: the top), at
/// `index`.
pub fn create(
    name: &str,
    parent: Option<&str>,
    kind: NewPlaylistKind,
    index: Option<usize>,
) -> PlaylistChange {
    PlaylistChange::Create {
        name: name.into(),
        parent: parent.map(Into::into),
        kind,
        index,
    }
}

pub fn rename(id: &str, name: &str) -> PlaylistChange {
    PlaylistChange::Rename {
        id: id.into(),
        name: name.into(),
    }
}

pub fn delete(id: &str) -> PlaylistChange {
    PlaylistChange::Delete { id: id.into() }
}

pub fn add_tracks(id: &str, tracks: &[&str], allow_duplicates: bool) -> PlaylistChange {
    PlaylistChange::AddTracks {
        id: id.into(),
        tracks: ids(tracks),
        allow_duplicates,
    }
}

pub fn remove_tracks(id: &str, tracks: &[&str]) -> PlaylistChange {
    PlaylistChange::RemoveTracks {
        id: id.into(),
        tracks: ids(tracks),
    }
}

pub fn reorder(id: &str, order: &[&str]) -> PlaylistChange {
    PlaylistChange::Reorder {
        id: id.into(),
        order: ids(order),
    }
}

pub fn playlist_edited(outcome: PlaylistOutcome) -> PlaylistEdited {
    match outcome {
        PlaylistOutcome::Edited(e) => e,
        other => panic!("expected edited, got {other:#?}"),
    }
}

pub fn playlist_refused(outcome: PlaylistOutcome) -> PlaylistRefusal {
    match outcome {
        PlaylistOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

pub fn playlist_failed(outcome: PlaylistOutcome) -> PlaylistFailure {
    match outcome {
        PlaylistOutcome::Failed(f) => f,
        other => panic!("expected failed, got {other:#?}"),
    }
}

/// `rbx_sdk::edit_cue`, nothing running (as [`add_track`]).
pub fn edit_cue(master: &Path, change: &CueChange, options: &EditCueOptions) -> CueOutcome {
    with_apps_running(&[], || rbx_sdk::edit_cue(master, change, options))
}

/// Granted cue-edit options with the fixture passphrase.
pub fn cue_granted() -> EditCueOptions {
    EditCueOptions {
        access: AccessMode::ReadWrite,
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        ..EditCueOptions::default()
    }
}

pub fn cue_edited(outcome: CueOutcome) -> CueEdited {
    match outcome {
        CueOutcome::Edited(e) => e,
        other => panic!("expected edited, got {other:#?}"),
    }
}

pub fn cue_refused(outcome: CueOutcome) -> CueRefusal {
    match outcome {
        CueOutcome::Refused(r) => r,
        other => panic!("expected refused, got {other:#?}"),
    }
}

pub fn cue_failed(outcome: CueOutcome) -> CueFailure {
    match outcome {
        CueOutcome::Failed(f) => f,
        other => panic!("expected failed, got {other:#?}"),
    }
}

/// Runs `sql` on the fixture library through a read-write open, as the
/// fixture builder fills it: a test's own setup, never a write under test.
pub fn raw_sql(lib: &Lib, sql: &str) {
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite)
        .unwrap()
        .connection()
        .execute_batch(sql)
        .unwrap();
}

/// The artwork path [`rows_a_delete_leaves`] gives the track.
pub const ARTWORK: &str = "/PIONEER/Artwork/0ab/0ab12345-6789/artwork.jpg";

/// Gives the track `id` what upstream's removal leaves beside its cues and
/// plays (the default fixture has those): a Tag List entry, a My Tag (with
/// its category), and the artwork path [`ARTWORK`]. Upstream's fixture
/// schema has no hot cue bank list tables, so none. Through [`raw_sql`].
pub fn rows_a_delete_leaves(lib: &Lib, id: &str) {
    let stamp = "'2026-01-01 00:00:00.000 +00:00'";
    let sql = format!(
        "BEGIN;
         INSERT INTO djmdSongTagList (ID, ContentID, TrackNo, UUID, rb_local_deleted, \
             rb_local_usn, created_at, updated_at) \
             VALUES ('fixture-tag-list-{id}', '{id}', 1, 'fixture-tl-{id}', 0, 1000, {stamp}, {stamp});
         INSERT INTO djmdMyTag (ID, Seq, Name, Attribute, ParentID, UUID, rb_local_deleted, \
             rb_local_usn, created_at, updated_at) \
             VALUES ('987650001', 1, 'Mood', 1, 'root', 'fixture-mt-1', 0, 1000, {stamp}, \
                     {stamp}), \
                    ('987650002', 1, 'Dark', 0, '987650001', 'fixture-mt-2', 0, 1000, {stamp}, \
                     {stamp});
         INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, rb_local_deleted, \
             rb_local_usn, created_at, updated_at) \
             VALUES ('fixture-my-tag-{id}', '987650002', '{id}', 1, 'fixture-smt-{id}', 0, 1000, \
                     {stamp}, {stamp});
         UPDATE djmdContent SET ImagePath = '{ARTWORK}' WHERE ID = '{id}';
         COMMIT;"
    );
    raw_sql(lib, &sql);
}

/// Every table's rows, but the tables named in `skip`: what an edit must
/// leave as it was.
pub fn tables_but(copy: &LibraryCopy, skip: &[&str]) -> BTreeMap<String, Vec<Vec<Option<String>>>> {
    copy.tables()
        .unwrap()
        .into_iter()
        .filter(|t| !skip.contains(&t.name.as_str()))
        .map(|t| (t.name, t.rows))
        .collect()
}

/// The live id of the row named `name` in a lookup table (`djmdArtist`,
/// `djmdKey`, ...), by its name column.
pub fn lookup_id(copy: &LibraryCopy, table: &str, column: &str, name: &str) -> Option<String> {
    let mut found: Vec<String> = rows_by_id(copy, table)
        .into_iter()
        .filter(|(_, r)| {
            r[column].as_deref() == Some(name) && r["rb_local_deleted"].as_deref() != Some("1")
        })
        .map(|(id, _)| id)
        .collect();
    assert!(found.len() <= 1, "{table}: {name} on {found:?}");
    found.pop()
}

/// `djmdKey` names of the live rows, sorted (a name may repeat).
pub fn key_names(copy: &LibraryCopy) -> Vec<String> {
    let tables = copy.tables().unwrap();
    let keys = tables.iter().find(|t| t.name == "djmdKey").unwrap();
    let name = keys.columns.iter().position(|c| c == "ScaleName").unwrap();
    let deleted = keys
        .columns
        .iter()
        .position(|c| c == "rb_local_deleted")
        .unwrap();
    let mut names: Vec<String> = keys
        .rows
        .iter()
        .filter(|r| r[deleted].as_deref() != Some("1"))
        .map(|r| r[name].clone().unwrap_or_default())
        .collect();
    names.sort();
    names
}

/// One table's rows as column-name maps, by `ID`.
pub fn rows_by_id(
    copy: &LibraryCopy,
    table: &str,
) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == table).unwrap();
    let id = t.columns.iter().position(|c| c == "ID").unwrap();
    t.rows
        .iter()
        .map(|r| {
            (
                r[id].clone().unwrap(),
                t.columns.iter().cloned().zip(r.iter().cloned()).collect(),
            )
        })
        .collect()
}

/// The file names in the analysis folder tree under the share (none for a
/// row-only add).
pub fn analysis_files(lib: &Lib) -> Vec<PathBuf> {
    files_under(&lib.share.join("PIONEER/USBANLZ"))
        .into_keys()
        .filter(|p| !p.to_string_lossy().ends_with('/'))
        .collect()
}

/// A 1x1 PNG with valid checksums, 70 bytes: an image upstream's import
/// decodes and files (the `testing` one is for sniffing only).
pub fn decodable_png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0x64,
        0x60, 0xF8, 0x5F, 0x0F, 0x00, 0x02, 0x87, 0x01, 0x80, 0xEB, 0x47, 0xBA, 0x92, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}
