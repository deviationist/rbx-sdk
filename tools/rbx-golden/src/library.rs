//! The `library` set: what a copy of a `master.db` says, read through the SDK.
//!
//! Its baseline is its own file (`baselines/<tag>/library.json`, own type,
//! `version: 1`) beside the analysis sets' files. It holds the library info,
//! every track's details and the playlist and history trees with their
//! member ids. The comparison is exact: this is a database read with no
//! numeric noise. See `docs/golden.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rbx_sdk::library::PlaylistKind;
use rbx_sdk::{
    LibraryCopy, LibraryInfo, LibraryOptions, PathMap, PlaylistNode, TrackDetails, TrackQuery,
    SDK_VERSION, UPSTREAM_TAG,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::args::Args;
use crate::compare::{FileChange, SetReport};
use crate::files::Fingerprint;
use crate::tolerance::Diff;
use crate::{baseline, exit, fsutil, pathmap};

/// The set's name, as `--set` and the file name spell it.
pub const SET: &str = "library";

/// The `master.db` copy a baseline was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub size: u64,
    pub mtime_ns: i64,
    /// The `-wal` file beside it, when there is one.
    pub wal: Option<Fingerprint>,
}

/// `baselines/<upstream-tag>/library.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryBaseline {
    pub version: u32,
    pub sdk_version: String,
    pub upstream_tag: String,
    /// Always `library`.
    pub set: String,
    pub created: String,
    pub source: Source,
    /// The path map the library was read with (`from=to;from=to`).
    pub path_map: String,
    pub info: LibraryInfo,
    /// Details by track id.
    pub tracks: BTreeMap<String, TrackDetails>,
    pub playlists: Vec<PlaylistNode>,
    pub histories: Vec<PlaylistNode>,
}

/// What one read of the library gave.
pub struct Capture {
    pub info: LibraryInfo,
    pub tracks: BTreeMap<String, TrackDetails>,
    pub playlists: Vec<PlaylistNode>,
    pub histories: Vec<PlaylistNode>,
}

fn source_of(master: &Path) -> Result<Source, String> {
    let print = fsutil::fingerprint(master)
        .ok_or_else(|| format!("cannot read the size and mtime of {}", master.display()))?;
    let mut wal = master.as_os_str().to_owned();
    wal.push("-wal");
    Ok(Source {
        size: print.size,
        mtime_ns: print.mtime_ns,
        wal: fsutil::fingerprint(Path::new(&wal)),
    })
}

/// A smart playlist keeps its node but no member ids, and its count is not
/// compared (it depends on today's date); its count is zeroed for the file.
fn tidy(mut nodes: Vec<PlaylistNode>) -> Vec<PlaylistNode> {
    for n in &mut nodes {
        if n.kind == PlaylistKind::Smart {
            n.track_ids = None;
        }
    }
    nodes
}

/// Reads the whole library from a private copy of `master`.
pub fn capture(
    master: &Path,
    map: &PathMap,
    passphrase: Option<String>,
) -> Result<Capture, String> {
    let options = LibraryOptions {
        path_map: map.clone(),
        passphrase,
    };
    let copy = LibraryCopy::open(master, &options)
        .map_err(|e| format!("cannot open the library copy: {e}"))?;
    let page = copy
        .tracks(&TrackQuery {
            limit: None,
            ..TrackQuery::default()
        })
        .map_err(|e| format!("cannot list the library copy: {e}"))?;
    let total = page.tracks.len();
    let mut tracks = BTreeMap::new();
    for (i, row) in page.tracks.iter().enumerate() {
        if (i + 1) % 500 == 0 || i + 1 == total {
            eprintln!("library [{}/{total}] tracks", i + 1);
        }
        let details = copy
            .track(&row.id)
            .map_err(|e| format!("cannot read track {}: {e}", row.id))?;
        tracks.insert(row.id.clone(), details);
    }
    Ok(Capture {
        info: copy.info(),
        tracks,
        playlists: tidy(copy.playlists(true)),
        histories: tidy(copy.histories(true)),
    })
}

fn document(capture: Capture, source: Source, map: &PathMap) -> LibraryBaseline {
    LibraryBaseline {
        version: 1,
        sdk_version: SDK_VERSION.to_string(),
        upstream_tag: UPSTREAM_TAG.to_string(),
        set: SET.to_string(),
        created: fsutil::now_iso(),
        source,
        path_map: map.to_string(),
        info: capture.info,
        tracks: capture.tracks,
        playlists: capture.playlists,
        histories: capture.histories,
    }
}

/// `baseline` for the library set: reads `RBX_GOLDEN_MASTER_DB` (a copy) and
/// returns what to write.
pub fn make_baseline() -> Result<LibraryBaseline, String> {
    let master = pathmap::master_db()?;
    let map = pathmap::from_env()?;
    let source = source_of(&master)?;
    let captured = capture(&master, &map, pathmap::passphrase())?;
    Ok(document(captured, source, &map))
}

pub fn load(path: &Path) -> Result<LibraryBaseline, String> {
    if !path.is_file() {
        return Err(format!(
            "no baseline at {} (run the `baseline` command first)",
            path.display()
        ));
    }
    let b: LibraryBaseline = fsutil::read_json(path)?;
    if b.version != 1 {
        return Err(format!(
            "unsupported baseline version {} in {}",
            b.version,
            path.display()
        ));
    }
    Ok(b)
}

// ---------------------------------------------------------------- compare

fn short(v: &Value) -> String {
    let text = v.to_string();
    if text.chars().count() > 120 {
        let cut: String = text.chars().take(117).collect();
        format!("{cut}...")
    } else {
        text
    }
}

/// Field-by-field differences of two JSON values: objects are walked (dotted
/// names), everything else is compared whole.
fn value_diffs(prefix: &str, a: &Value, b: &Value, out: &mut Vec<(String, String)>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for key in keys {
                let name = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                value_diffs(
                    &name,
                    x.get(key).unwrap_or(&Value::Null),
                    y.get(key).unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        _ if a == b => {}
        _ => out.push((prefix.to_string(), format!("{} -> {}", short(a), short(b)))),
    }
}

fn to_value<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn node_value(n: &PlaylistNode) -> Value {
    let mut v = to_value(n);
    if n.kind == PlaylistKind::Smart {
        if let Some(o) = v.as_object_mut() {
            o.remove("track_count");
            o.remove("track_ids");
        }
    }
    v
}

fn change(path: String, scope: &str, fields: Vec<(String, String)>) -> FileChange {
    FileChange {
        path,
        diffs: fields
            .into_iter()
            .map(|(f, detail)| Diff {
                field: format!("{scope}.{f}"),
                detail,
            })
            .collect(),
    }
}

fn one(path: String, scope: &str, field: &str, detail: &str) -> FileChange {
    change(path, scope, vec![(field.to_string(), detail.to_string())])
}

/// Compares two lists of values keyed by id. `label` names an entry in the
/// report; ids missing on either side are changes.
fn compare_keyed(
    scope: &str,
    base: &BTreeMap<String, (String, Value)>,
    now: &BTreeMap<String, (String, Value)>,
    out: &mut Vec<FileChange>,
) {
    for (id, (label, b)) in base {
        match now.get(id) {
            None => out.push(one(
                format!("{scope} {id} ({label})"),
                scope,
                "missing",
                "in the baseline, not in the library now",
            )),
            Some((_, n)) => {
                let mut fields = Vec::new();
                value_diffs("", b, n, &mut fields);
                if !fields.is_empty() {
                    out.push(change(format!("{scope} {id} ({label})"), scope, fields));
                }
            }
        }
    }
    for (id, (label, _)) in now {
        if !base.contains_key(id) {
            out.push(one(
                format!("{scope} {id} ({label})"),
                scope,
                "extra",
                "in the library now, not in the baseline",
            ));
        }
    }
}

fn tree_map(nodes: &[PlaylistNode]) -> BTreeMap<String, (String, Value)> {
    nodes
        .iter()
        .map(|n| (n.id.clone(), (n.name.clone(), node_value(n))))
        .collect()
}

fn compare_tree(
    scope: &str,
    base: &[PlaylistNode],
    now: &[PlaylistNode],
    out: &mut Vec<FileChange>,
) {
    compare_keyed(scope, &tree_map(base), &tree_map(now), out);
    // The same nodes in another order (depth first, siblings by position).
    let ids = |nodes: &[PlaylistNode], other: &[PlaylistNode]| -> Vec<String> {
        let keep: BTreeSet<&str> = other.iter().map(|n| n.id.as_str()).collect();
        nodes
            .iter()
            .filter(|n| keep.contains(n.id.as_str()))
            .map(|n| n.id.clone())
            .collect()
    };
    if ids(base, now) != ids(now, base) {
        out.push(one(
            format!("{scope} tree"),
            scope,
            "order",
            "the nodes come in a different order",
        ));
    }
}

/// Everything that differs between the baseline and a fresh read. `info.source`
/// and `info.provenance` are what produced the read, not what it says, so they
/// are not compared.
pub fn diff(base: &LibraryBaseline, now: &Capture) -> Vec<FileChange> {
    let mut out = Vec::new();
    let mut info = Vec::new();
    for (name, a, b) in [
        (
            "schema_version",
            u64::from(base.info.schema_version),
            u64::from(now.info.schema_version),
        ),
        ("tracks", base.info.tracks as u64, now.info.tracks as u64),
        (
            "playlists",
            base.info.playlists as u64,
            now.info.playlists as u64,
        ),
        ("folders", base.info.folders as u64, now.info.folders as u64),
        (
            "smart_playlists",
            base.info.smart_playlists as u64,
            now.info.smart_playlists as u64,
        ),
        (
            "histories",
            base.info.histories as u64,
            now.info.histories as u64,
        ),
    ] {
        if a != b {
            info.push((name.to_string(), format!("{a} -> {b}")));
        }
    }
    if !info.is_empty() {
        out.push(change("info".into(), "info", info));
    }
    let tracks = |m: &BTreeMap<String, TrackDetails>| -> BTreeMap<String, (String, Value)> {
        m.iter()
            .map(|(id, d)| (id.clone(), (d.summary.title.clone(), to_value(d))))
            .collect()
    };
    compare_keyed(
        "track",
        &tracks(&base.tracks),
        &tracks(&now.tracks),
        &mut out,
    );
    compare_tree("playlist", &base.playlists, &now.playlists, &mut out);
    compare_tree("history", &base.histories, &now.histories, &mut out);
    out
}

/// `compare` for the library set.
pub fn compare(args: &Args, golden: &Path) -> (SetReport, u8) {
    let mut report = SetReport {
        set: SET.to_string(),
        ..SetReport::default()
    };
    let path = args.baseline_file.clone().unwrap_or_else(|| {
        baseline::baseline_path(
            golden,
            &fsutil::sanitize_label(args.baseline.as_deref().unwrap_or(UPSTREAM_TAG)),
            SET,
        )
    });
    report.baseline_file = path.display().to_string();
    let fail = |mut report: SetReport, why: String| {
        report.error = Some(why);
        (report, exit::CONFIG)
    };
    let base = match load(&path) {
        Ok(b) => b,
        Err(e) => return fail(report, e),
    };
    if base.set != SET {
        let why = format!(
            "{} is a baseline of set `{}`, but set `{SET}` was asked for",
            path.display(),
            base.set
        );
        return fail(report, why);
    }
    let master = match pathmap::master_db() {
        Ok(m) => m,
        Err(e) => return fail(report, e),
    };
    let map = match pathmap::from_env() {
        Ok(m) => m,
        Err(e) => return fail(report, e),
    };
    let source = match source_of(&master) {
        Ok(s) => s,
        Err(e) => return fail(report, e),
    };
    if source != base.source {
        let why = format!(
            "the master.db copy changed since the baseline: re-baseline the library set \
             (now {}, baseline {})",
            describe(&source),
            describe(&base.source)
        );
        return fail(report, why);
    }
    if map.to_string() != base.path_map {
        let why = format!(
            "{} is `{map}`, the baseline was read with `{}`: use the same map or re-baseline",
            pathmap::PATH_MAP,
            base.path_map
        );
        return fail(report, why);
    }
    let captured = match capture(&master, &map, pathmap::passphrase()) {
        Ok(c) => c,
        Err(e) => return fail(report, e),
    };
    report.compared = base.tracks.len();
    report.changed = diff(&base, &captured);
    for c in &report.changed {
        for d in &c.diffs {
            *report.field_summary.entry(d.field.clone()).or_default() += 1;
        }
    }
    if let Some(out) = &args.results_out {
        let doc = document(captured, source, &map);
        if let Err(e) = fsutil::write_json(out, &doc) {
            return fail(report, e);
        }
    }
    let code = if report.changed.is_empty() {
        exit::OK
    } else {
        exit::CHANGED
    };
    (report, code)
}

fn describe(s: &Source) -> String {
    let wal = s.wal.map_or_else(
        || "no wal".to_string(),
        |w| format!("wal {} bytes, mtime_ns {}", w.size, w.mtime_ns),
    );
    format!("size {}, mtime_ns {}, {wal}", s.size, s.mtime_ns)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::testlib;
    use rbx_sdk::testing::{fixture_library, ids, LibrarySpec};

    fn node(id: &str, kind: PlaylistKind, count: usize, members: Option<&[&str]>) -> PlaylistNode {
        PlaylistNode {
            schema_version: 1,
            id: id.into(),
            parent_id: None,
            name: format!("n{id}"),
            kind,
            path: vec![format!("n{id}")],
            position: 1,
            track_count: count,
            track_ids: members.map(|m| m.iter().map(ToString::to_string).collect()),
        }
    }

    #[test]
    fn value_diffs_walk_objects_and_name_the_field() {
        let a = serde_json::json!({"x": 1, "cues": {"hot_cues": 2, "loops": 0}, "l": [1, 2]});
        let b = serde_json::json!({"x": 1, "cues": {"hot_cues": 3, "loops": 0}, "l": [1, 3]});
        let mut out = Vec::new();
        value_diffs("", &a, &b, &mut out);
        let names: Vec<_> = out.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(names, ["cues.hot_cues", "l"]);
        assert_eq!(out[0].1, "2 -> 3");
    }

    #[test]
    fn smart_playlists_ignore_count_and_members_but_others_do_not() {
        let smart_a = node("1", PlaylistKind::Smart, 3, None);
        let smart_b = node("1", PlaylistKind::Smart, 9, None);
        let mut out = Vec::new();
        compare_tree("playlist", &[smart_a], &[smart_b], &mut out);
        assert!(out.is_empty(), "{out:?}");

        let plain_a = node("2", PlaylistKind::Playlist, 1, Some(&["a"]));
        let plain_b = node("2", PlaylistKind::Playlist, 1, Some(&["b"]));
        compare_tree("playlist", &[plain_a], &[plain_b], &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].diffs[0].field, "playlist.track_ids");
        assert!(out[0].path.starts_with("playlist 2 "));
    }

    #[test]
    fn missing_and_extra_ids_and_order_are_changes() {
        let a = node("1", PlaylistKind::Folder, 0, Some(&[]));
        let b = node("2", PlaylistKind::Folder, 0, Some(&[]));
        let c = node("3", PlaylistKind::Folder, 0, Some(&[]));
        let mut out = Vec::new();
        compare_tree(
            "history",
            &[a.clone(), b.clone()],
            &[a.clone(), c],
            &mut out,
        );
        let fields: Vec<_> = out.iter().map(|c| c.diffs[0].field.as_str()).collect();
        assert_eq!(fields, ["history.missing", "history.extra"]);
        let mut out = Vec::new();
        compare_tree("history", &[a.clone(), b.clone()], &[b, a], &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].diffs[0].field, "history.order");
    }

    #[test]
    fn a_fixture_library_is_clean_against_itself_and_a_change_names_field_and_id() {
        if !testlib::ready("library capture") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let spec = LibrarySpec::default();
        let master = fixture_library(dir.path(), &spec).unwrap();
        let map = PathMap::parse("/library-prefix=/local").unwrap();
        // The fixture is encrypted with its own passphrase.
        let read = || capture(&master, &map, Some(testlib::PASSPHRASE.into())).unwrap();
        let base = document(read(), source_of(&master).unwrap(), &map);
        assert_eq!(base.tracks.len(), spec.tracks.len());
        assert!(base.playlists.iter().any(|n| n.id == ids::FAST));
        assert!(diff(&base, &read()).is_empty());

        // A tampered baseline: one track's title, one playlist's members.
        let mut tampered = base.clone();
        let id = &spec.tracks[2].id;
        tampered.tracks.get_mut(id).unwrap().summary.title = "Tampered".into();
        if let Some(n) = tampered.playlists.iter_mut().find(|n| n.id == ids::PEAK) {
            n.track_ids.get_or_insert_with(Vec::new).push("1".into());
        }
        tampered.tracks.remove(&spec.tracks[0].id);
        let changes = diff(&tampered, &read());
        let find = |prefix: &str| changes.iter().find(|c| c.path.starts_with(prefix)).unwrap();
        assert_eq!(find(&format!("track {id} ")).diffs[0].field, "track.title");
        assert_eq!(
            find(&format!("playlist {} ", ids::PEAK)).diffs[0].field,
            "playlist.track_ids"
        );
        assert_eq!(
            find(&format!("track {} ", spec.tracks[0].id)).diffs[0].field,
            "track.extra"
        );
        // The file round-trips.
        let text = serde_json::to_string(&base).unwrap();
        assert_eq!(
            serde_json::from_str::<LibraryBaseline>(&text).unwrap(),
            base
        );
    }

    #[test]
    fn the_source_fingerprint_names_size_mtime_and_wal() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("master.db");
        std::fs::write(&db, b"abc").unwrap();
        let s = source_of(&db).unwrap();
        assert_eq!(s.size, 3);
        assert_eq!(s.wal, None);
        std::fs::write(dir.path().join("master.db-wal"), b"wal!").unwrap();
        let s2 = source_of(&db).unwrap();
        assert_eq!(s2.wal.unwrap().size, 4);
        assert_ne!(s, s2);
        assert!(describe(&s2).contains("wal 4 bytes"));
    }
}
