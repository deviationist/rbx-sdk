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
#[serde(try_from = "RawBaseline")]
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
    /// Which track keys added since `version: 1` the file holds, read from
    /// its JSON (not written): a key missing from a track is what tells a
    /// baseline written before the field, whose tracks read it as empty.
    #[serde(skip)]
    pub keys: TrackKeys,
}

/// Whether every track of a baseline file holds a key added since
/// `version: 1`. A fresh read holds them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackKeys {
    pub my_tags: bool,
    pub artwork_path: bool,
}

impl Default for TrackKeys {
    fn default() -> Self {
        Self {
            my_tags: true,
            artwork_path: true,
        }
    }
}

/// A baseline as its file holds it, the tracks as raw JSON, so the keys
/// they hold can be told before they are read as `TrackDetails`.
#[derive(Deserialize)]
struct RawBaseline {
    version: u32,
    sdk_version: String,
    upstream_tag: String,
    set: String,
    created: String,
    source: Source,
    path_map: String,
    info: LibraryInfo,
    tracks: BTreeMap<String, Value>,
    playlists: Vec<PlaylistNode>,
    histories: Vec<PlaylistNode>,
}

impl TryFrom<RawBaseline> for LibraryBaseline {
    type Error = String;

    fn try_from(raw: RawBaseline) -> Result<Self, String> {
        let every = |key: &str| {
            raw.tracks
                .values()
                .all(|t| t.as_object().is_some_and(|o| o.contains_key(key)))
        };
        let keys = TrackKeys {
            my_tags: every("my_tags"),
            artwork_path: every("artwork_path"),
        };
        let tracks = raw
            .tracks
            .into_iter()
            .map(|(id, value)| {
                serde_json::from_value(value)
                    .map(|d| (id.clone(), d))
                    .map_err(|e| format!("track {id}: {e}"))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            version: raw.version,
            sdk_version: raw.sdk_version,
            upstream_tag: raw.upstream_tag,
            set: raw.set,
            created: raw.created,
            source: raw.source,
            path_map: raw.path_map,
            info: raw.info,
            tracks,
            playlists: raw.playlists,
            histories: raw.histories,
            keys,
        })
    }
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

/// What a smart playlist's rule admits depends on today's date, so nothing
/// derived from a smart playlist is compared. The node itself stays (name,
/// kind, place in the tree); its member ids are dropped; its `track_count` is
/// stored as read and ignored at compare. A folder's members are rebuilt from
/// its plain-playlist descendants only (each track once, first seen first), and
/// its count follows; and a track's `playlists` lose the smart ones.
fn settle(
    info: LibraryInfo,
    mut tracks: BTreeMap<String, TrackDetails>,
    mut playlists: Vec<PlaylistNode>,
    histories: Vec<PlaylistNode>,
) -> Capture {
    let smart: BTreeSet<String> = playlists
        .iter()
        .filter(|n| n.kind == PlaylistKind::Smart)
        .map(|n| n.id.clone())
        .collect();
    for d in tracks.values_mut() {
        d.playlists.retain(|p| !smart.contains(&p.id));
    }
    let parents: BTreeMap<String, Option<String>> = playlists
        .iter()
        .map(|n| (n.id.clone(), n.parent_id.clone()))
        .collect();
    let under = |node: &PlaylistNode, folder: &str| -> bool {
        let mut at = node.parent_id.clone();
        let mut hops = 0;
        while let Some(id) = at {
            if id == folder {
                return true;
            }
            hops += 1;
            if hops > parents.len() {
                break;
            }
            at = parents.get(&id).cloned().flatten();
        }
        false
    };
    let rebuilt: Vec<Option<Vec<String>>> = playlists
        .iter()
        .map(|f| {
            (f.kind == PlaylistKind::Folder && f.track_ids.is_some()).then(|| {
                let mut seen = BTreeSet::new();
                let mut ids = Vec::new();
                for n in &playlists {
                    if n.kind == PlaylistKind::Playlist && under(n, &f.id) {
                        for id in n.track_ids.iter().flatten() {
                            if seen.insert(id.clone()) {
                                ids.push(id.clone());
                            }
                        }
                    }
                }
                ids
            })
        })
        .collect();
    for (n, ids) in playlists.iter_mut().zip(rebuilt) {
        if let Some(ids) = ids {
            n.track_count = ids.len();
            n.track_ids = Some(ids);
        }
        if n.kind == PlaylistKind::Smart {
            n.track_ids = None;
        }
    }
    Capture {
        info,
        tracks,
        playlists,
        histories,
    }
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
    Ok(settle(
        copy.info(),
        tracks,
        copy.playlists(true),
        copy.histories(true),
    ))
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
        keys: TrackKeys::default(),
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

/// Whether the baseline was written before the SDK gave a track's
/// `color_id`: a track of it has `color_id` 0 while its `color` is set. A
/// fresh read never gives that pair (`color_id` is 0 exactly when `color`
/// is null); a file without the key reads it as 0.
fn predates_color_id(base: &LibraryBaseline) -> bool {
    base.tracks
        .values()
        .any(|d| d.summary.color_id == 0 && d.summary.color.is_some())
}

/// Whether the baseline was written before the SDK gave a track's
/// `my_tags`: a track of its file has no such key (`TrackKeys`), and reads
/// it as empty.
fn predates_my_tags(base: &LibraryBaseline) -> bool {
    !base.keys.my_tags
}

/// Whether the baseline was written before the SDK gave a track's
/// `artwork_path`: a track of its file has no such key, and reads it as
/// `None`.
fn predates_artwork_path(base: &LibraryBaseline) -> bool {
    !base.keys.artwork_path
}

/// Everything that differs between the baseline and a fresh read. `info.source`
/// and `info.provenance` are what produced the read, not what it says, so they
/// are not compared. Nor is a track's `mapped`, nor its `color_id` against a
/// baseline written before it, nor its `my_tags` or `artwork_path` against
/// a baseline written before them (see `tracks` below).
pub fn diff(base: &LibraryBaseline, now: &Capture) -> Vec<FileChange> {
    let mut out = Vec::new();
    // Everything in `info` but what produced the read (`source`, `provenance`),
    // so a field added to `LibraryInfo` is compared without an edit here.
    let info_value = |i: &LibraryInfo| {
        let mut v = to_value(i);
        if let Some(o) = v.as_object_mut() {
            o.remove("source");
            o.remove("provenance");
        }
        v
    };
    let mut info = Vec::new();
    value_diffs(
        "",
        &info_value(&base.info),
        &info_value(&now.info),
        &mut info,
    );
    if !info.is_empty() {
        out.push(change("info".into(), "info", info));
    }
    // `mapped` (whether a path-map pair matched the track's path) is left out
    // on both sides. It says nothing the comparison does not already hold: it
    // follows from `library_path`, which is compared, and the path map, which
    // the fingerprint rule pins (another map is exit 30). And a baseline
    // written by SDK 0.2.0 has no such key, so comparing it would report
    // every track of an unchanged library as CHANGED.
    // `color_id` is compared, unlike `mapped`: it holds what `color` lacks
    // when two of the library's colours share a name. Only against a
    // baseline written before it (`predates_color_id`) is it left out on
    // both sides: such a file reads it as 0, which would report every
    // coloured track as CHANGED. The colour is then still compared, as
    // `color`.
    // `my_tags` and `artwork_path` are compared too, but not against a
    // baseline written before them (`predates_my_tags`,
    // `predates_artwork_path`: a track of the file lacks the key): such a
    // file reads every track's as empty, which would report every tagged
    // track, or every track with artwork, as CHANGED.
    let without_color_id = predates_color_id(base);
    let without_my_tags = predates_my_tags(base);
    let without_artwork_path = predates_artwork_path(base);
    let tracks = |m: &BTreeMap<String, TrackDetails>| -> BTreeMap<String, (String, Value)> {
        m.iter()
            .map(|(id, d)| {
                let mut v = to_value(d);
                if let Some(o) = v.as_object_mut() {
                    o.remove("mapped");
                    if without_color_id {
                        o.remove("color_id");
                    }
                    if without_my_tags {
                        o.remove("my_tags");
                    }
                    if without_artwork_path {
                        o.remove("artwork_path");
                    }
                }
                (id.clone(), (d.summary.title.clone(), v))
            })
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

    fn plain_info() -> LibraryInfo {
        LibraryInfo {
            schema_version: 1,
            source: "a/master.db".into(),
            tracks: 3,
            playlists: 1,
            folders: 1,
            smart_playlists: 1,
            histories: 0,
            provenance: rbx_sdk::library::LibraryProvenance::current(),
        }
    }

    fn day(smart_members: &[&str]) -> Capture {
        // Folder F holds plain P (a, b) and smart S; upstream lists the smart
        // list's members in the folder too, and in the tracks' playlists.
        let mut f = node("F", PlaylistKind::Folder, 0, None);
        let mut p = node("P", PlaylistKind::Playlist, 2, Some(&["a", "b"]));
        let mut s = node(
            "S",
            PlaylistKind::Smart,
            smart_members.len(),
            Some(smart_members),
        );
        p.parent_id = Some("F".into());
        s.parent_id = Some("F".into());
        let mut all: Vec<String> = vec!["a".into(), "b".into()];
        all.extend(smart_members.iter().map(ToString::to_string));
        f.track_count = all.len();
        f.track_ids = Some(all);
        let mut tracks = BTreeMap::new();
        for id in ["a", "b", "c"] {
            let mut d = track_details(id);
            if id != "c" {
                d.playlists.push(playref("P"));
            }
            if smart_members.contains(&id) {
                d.playlists.push(playref("S"));
            }
            tracks.insert(id.to_string(), d);
        }
        settle(plain_info(), tracks, vec![f, p, s], Vec::new())
    }

    fn playref(id: &str) -> rbx_sdk::library::PlaylistRef {
        rbx_sdk::library::PlaylistRef {
            id: id.into(),
            name: id.into(),
            path: vec![id.into()],
        }
    }

    fn track_details(id: &str) -> TrackDetails {
        let text = r#"{
            "schema_version": 1, "id": "@@", "position": 1, "title": "@@", "artist": null,
            "album": null, "genre": null, "label": null, "key": null, "bpm": null,
            "bpm_x100": null, "duration_sec": 1, "rating": 0, "color": null,
            "date_added": null, "file_type": null, "file_size": 1, "file_name": "x",
            "library_path": "/x", "local_path": "/x",
            "analysis": {"analyzed": false, "locked": false, "has_analysis_file": false},
            "album_artist": null, "original_artist": null, "composer": null,
            "remixer": null, "lyricist": null, "mix_name": null, "comment": null,
            "message": null, "year": null, "release_date": null, "track_number": null,
            "disc_number": null, "bitrate_kbps": 0, "sample_rate": 0, "bit_depth": 0,
            "play_count": 0, "date_created": null,
            "cues": {"hot_cues": 0, "hot_letters": "", "memory_cues": 0, "loops": 0,
                     "active_loop": false},
            "playlists": []
        }"#
        .replace("@@", id);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        serde_json::from_value(v).unwrap()
    }

    fn src() -> Source {
        Source {
            size: 1,
            mtime_ns: 1,
            wal: None,
        }
    }

    #[test]
    fn a_date_dependent_smart_playlist_is_no_change() {
        // Today the rule admits `c`; after a date boundary it admits `a`.
        let before = day(&["c"]);
        let after = day(&["a"]);
        // The smart members left the folder and the tracks' playlists.
        let folder = before.playlists.iter().find(|n| n.id == "F").unwrap();
        assert_eq!(folder.track_ids.as_deref().unwrap(), ["a", "b"]);
        assert_eq!(folder.track_count, 2);
        assert_eq!(before.tracks["c"].playlists.len(), 0);
        let smart = before.playlists.iter().find(|n| n.id == "S").unwrap();
        assert_eq!(smart.track_ids, None);
        let base = document(before, src(), &PathMap::default());
        assert!(diff(&base, &after).is_empty(), "{:?}", diff(&base, &after));
        // A real change to a plain playlist is still one.
        let mut changed = day(&["a"]);
        changed
            .playlists
            .iter_mut()
            .find(|n| n.id == "P")
            .unwrap()
            .track_ids = Some(vec!["a".into()]);
        assert!(!diff(&base, &changed).is_empty());
    }

    /// A baseline SDK 0.2.0 wrote has no `mapped` key; 0.3.0 reads the same
    /// library with `mapped` set on every track with a path. That is no
    /// change, in either direction, and a real change beside it still is.
    #[test]
    fn mapped_is_not_compared_and_a_real_change_beside_it_still_is() {
        // The baseline comes from JSON without the key, as an old file does.
        let old = day(&[]);
        assert!(old.tracks.values().all(|d| d.summary.mapped.is_none()));
        let base = document(old, src(), &PathMap::parse("/x=/local").unwrap());
        let text = serde_json::to_string(&base).unwrap();
        assert!(!text.contains("mapped"), "a 0.2.0-shaped file");
        let base: LibraryBaseline = serde_json::from_str(&text).unwrap();

        // The same library read now: some tracks mapped, one not.
        let flagged = || {
            let mut now = day(&[]);
            for (id, d) in &mut now.tracks {
                d.summary.mapped = Some(id != "c");
            }
            now
        };
        let now = flagged();
        assert_eq!(now.tracks["a"].summary.mapped, Some(true));
        assert_eq!(now.tracks["c"].summary.mapped, Some(false));
        assert!(diff(&base, &now).is_empty(), "{:?}", diff(&base, &now));

        // The other way round: a baseline that has the key, a read without.
        let with_key = document(flagged(), src(), &PathMap::parse("/x=/local").unwrap());
        assert!(serde_json::to_string(&with_key)
            .unwrap()
            .contains("\"mapped\":true"));
        assert!(diff(&with_key, &day(&[])).is_empty());
        // Two reads that disagree on the flag alone are still no change.
        let mut other = flagged();
        other.tracks.get_mut("a").unwrap().summary.mapped = Some(false);
        assert!(diff(&with_key, &other).is_empty());

        // A real change beside the flag is reported, and only it.
        let mut edited = flagged();
        edited.tracks.get_mut("b").unwrap().summary.bpm_x100 = Some(12_345);
        edited.tracks.get_mut("a").unwrap().summary.local_path = "/local/moved".into();
        let changes = diff(&base, &edited);
        let fields: Vec<(&str, &str)> = changes
            .iter()
            .flat_map(|c| c.diffs.iter().map(|d| (c.path.as_str(), d.field.as_str())))
            .collect();
        assert_eq!(
            fields,
            [
                ("track a (a)", "track.local_path"),
                ("track b (b)", "track.bpm_x100")
            ]
        );
    }

    /// The library `day` reads with every track coloured: Orange, id 3.
    fn coloured() -> Capture {
        let mut now = day(&[]);
        for d in now.tracks.values_mut() {
            d.summary.color = Some("Orange".into());
            d.summary.color_id = 3;
        }
        now
    }

    /// Each difference as (path, field).
    fn fields(changes: &[FileChange]) -> Vec<(&str, &str)> {
        changes
            .iter()
            .flat_map(|c| c.diffs.iter().map(|d| (c.path.as_str(), d.field.as_str())))
            .collect()
    }

    /// A baseline written before `color_id` reads it as 0; the same library
    /// read now has each colour's id. That is no change, and a change of the
    /// colour beside it still is, as `color`.
    #[test]
    fn color_id_is_not_compared_against_a_baseline_that_predates_it() {
        // The baseline comes from JSON without the key, as an old file does.
        let mut value =
            serde_json::to_value(document(coloured(), src(), &PathMap::default())).unwrap();
        for d in value["tracks"].as_object_mut().unwrap().values_mut() {
            d.as_object_mut().unwrap().remove("color_id").unwrap();
        }
        let base: LibraryBaseline = serde_json::from_value(value).unwrap();
        assert!(base.tracks.values().all(|d| d.summary.color_id == 0));
        assert!(predates_color_id(&base));
        assert!(
            diff(&base, &coloured()).is_empty(),
            "{:?}",
            diff(&base, &coloured())
        );

        let mut recoloured = coloured();
        let b = recoloured.tracks.get_mut("b").unwrap();
        b.summary.color = Some("Green".into());
        b.summary.color_id = 5;
        assert_eq!(
            fields(&diff(&base, &recoloured)),
            [("track b (b)", "track.color")]
        );
    }

    /// A baseline that has `color_id` (every file the SDK writes now), or
    /// that cannot be told from one (no coloured track), is compared on it:
    /// another id under the same name, which two of the library's colours
    /// can share, is a change `color` alone would miss.
    #[test]
    fn color_id_is_compared_against_a_baseline_that_has_it() {
        let text =
            serde_json::to_string(&document(coloured(), src(), &PathMap::default())).unwrap();
        assert!(text.contains("\"color_id\":3"));
        let base: LibraryBaseline = serde_json::from_str(&text).unwrap();
        assert!(!predates_color_id(&base));
        assert!(
            diff(&base, &coloured()).is_empty(),
            "{:?}",
            diff(&base, &coloured())
        );

        // Track b now in colour 5, which the library also names Orange.
        let mut renamed = coloured();
        renamed.tracks.get_mut("b").unwrap().summary.color_id = 5;
        assert_eq!(
            fields(&diff(&base, &renamed)),
            [("track b (b)", "track.color_id")]
        );

        // No coloured track: nothing tells it from a baseline that has the
        // key, and a fresh read of the same library agrees on every id.
        let plain = document(day(&[]), src(), &PathMap::default());
        assert!(!predates_color_id(&plain));
        assert!(diff(&plain, &day(&[])).is_empty());
        let mut recoloured = day(&[]);
        let b = recoloured.tracks.get_mut("b").unwrap();
        b.summary.color = Some("Green".into());
        b.summary.color_id = 5;
        assert_eq!(
            fields(&diff(&plain, &recoloured)),
            [
                ("track b (b)", "track.color"),
                ("track b (b)", "track.color_id")
            ]
        );
    }

    /// The library `day` reads with track b tagged Peak.
    fn tagged() -> Capture {
        let mut now = day(&[]);
        now.tracks.get_mut("b").unwrap().my_tags = vec![rbx_sdk::MyTagRef {
            id: "71".into(),
            name: "Peak".into(),
            category: "Situation".into(),
        }];
        now
    }

    /// A baseline written before `my_tags` reads every track's as empty;
    /// the same library read now has its tags. That is no change, and a
    /// change beside it still is.
    #[test]
    fn my_tags_are_not_compared_against_a_baseline_without_the_key() {
        // The baseline comes from JSON without the key, as an old file does.
        let mut value =
            serde_json::to_value(document(tagged(), src(), &PathMap::default())).unwrap();
        for d in value["tracks"].as_object_mut().unwrap().values_mut() {
            d.as_object_mut().unwrap().remove("my_tags").unwrap();
        }
        let base: LibraryBaseline = serde_json::from_value(value).unwrap();
        assert!(predates_my_tags(&base));
        assert!(
            diff(&base, &tagged()).is_empty(),
            "{:?}",
            diff(&base, &tagged())
        );
        let mut retimed = tagged();
        retimed.tracks.get_mut("b").unwrap().summary.bpm_x100 = Some(12_900);
        assert_eq!(
            fields(&diff(&base, &retimed)),
            [("track b (b)", "track.bpm_x100")]
        );
    }

    /// A baseline whose tracks hold the key is compared on `my_tags`, also
    /// when no track of it has a tag: a tag gained is a change.
    #[test]
    fn my_tags_are_compared_against_a_baseline_with_the_key_and_no_tag() {
        let text = serde_json::to_string(&document(day(&[]), src(), &PathMap::default())).unwrap();
        let base: LibraryBaseline = serde_json::from_str(&text).unwrap();
        assert!(!predates_my_tags(&base));
        assert!(diff(&base, &day(&[])).is_empty());
        assert_eq!(
            fields(&diff(&base, &tagged())),
            [("track b (b)", "track.my_tags")]
        );
    }

    /// One track without the key is enough: the file predates the field.
    #[test]
    fn one_track_without_a_key_marks_the_baseline_as_older() {
        let mut value =
            serde_json::to_value(document(with_artwork(), src(), &PathMap::default())).unwrap();
        value["tracks"]["a"]
            .as_object_mut()
            .unwrap()
            .remove("artwork_path")
            .unwrap();
        let base: LibraryBaseline = serde_json::from_value(value).unwrap();
        assert!(predates_artwork_path(&base));
        assert!(!predates_my_tags(&base));
    }

    /// A baseline with a tagged track is compared on `my_tags`: a tag lost,
    /// gained or named otherwise is a change.
    #[test]
    fn my_tags_are_compared_against_a_baseline_with_a_tag() {
        let base = document(tagged(), src(), &PathMap::default());
        assert!(!predates_my_tags(&base));
        assert!(diff(&base, &tagged()).is_empty());

        let mut untagged = tagged();
        untagged.tracks.get_mut("b").unwrap().my_tags.clear();
        assert_eq!(
            fields(&diff(&base, &untagged)),
            [("track b (b)", "track.my_tags")]
        );
        let mut renamed = tagged();
        renamed.tracks.get_mut("b").unwrap().my_tags[0].name = "Warm-up".into();
        assert_eq!(
            fields(&diff(&base, &renamed)),
            [("track b (b)", "track.my_tags")]
        );
    }

    /// The library `day` reads with track b's artwork.
    fn with_artwork() -> Capture {
        let mut now = day(&[]);
        now.tracks.get_mut("b").unwrap().artwork_path =
            Some("/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png".into());
        now
    }

    /// A baseline written before `artwork_path` reads every track's as
    /// `None`; the same library read now has its artwork. That is no change,
    /// and a change beside it still is.
    #[test]
    fn artwork_paths_are_not_compared_against_a_baseline_without_the_key() {
        let mut value =
            serde_json::to_value(document(with_artwork(), src(), &PathMap::default())).unwrap();
        for d in value["tracks"].as_object_mut().unwrap().values_mut() {
            d.as_object_mut().unwrap().remove("artwork_path").unwrap();
        }
        let base: LibraryBaseline = serde_json::from_value(value).unwrap();
        assert!(predates_artwork_path(&base));
        assert!(diff(&base, &with_artwork()).is_empty());
        let mut retimed = with_artwork();
        retimed.tracks.get_mut("b").unwrap().summary.bpm_x100 = Some(12_900);
        assert_eq!(
            fields(&diff(&base, &retimed)),
            [("track b (b)", "track.bpm_x100")]
        );
    }

    /// A baseline whose tracks hold the key, even with no artwork, is
    /// compared on `artwork_path`: artwork gained is a change.
    #[test]
    fn artwork_paths_are_compared_against_a_baseline_with_the_key_and_none() {
        let text = serde_json::to_string(&document(day(&[]), src(), &PathMap::default())).unwrap();
        let base: LibraryBaseline = serde_json::from_str(&text).unwrap();
        assert!(!predates_artwork_path(&base));
        assert_eq!(
            fields(&diff(&base, &with_artwork())),
            [("track b (b)", "track.artwork_path")]
        );
    }

    /// A baseline with artwork is compared on `artwork_path`: artwork lost,
    /// gained or moved is a change.
    #[test]
    fn artwork_paths_are_compared_against_a_baseline_with_artwork() {
        let base = document(with_artwork(), src(), &PathMap::default());
        assert!(!predates_artwork_path(&base));
        assert!(diff(&base, &with_artwork()).is_empty());
        let mut cleared = with_artwork();
        cleared.tracks.get_mut("b").unwrap().artwork_path = None;
        assert_eq!(
            fields(&diff(&base, &cleared)),
            [("track b (b)", "track.artwork_path")]
        );
        let mut gained = with_artwork();
        gained.tracks.get_mut("a").unwrap().artwork_path = Some("/PIONEER/Artwork/a.jpg".into());
        assert_eq!(
            fields(&diff(&base, &gained)),
            [("track a (a)", "track.artwork_path")]
        );
    }

    #[test]
    fn info_is_compared_whole_except_source_and_provenance() {
        let base = document(day(&[]), src(), &PathMap::default());
        let mut now = day(&[]);
        now.info.source = "elsewhere/master.db".into();
        now.info.provenance.sdk_version = "other".into();
        assert!(diff(&base, &now).is_empty());
        now.info.folders += 1;
        now.info.histories += 2;
        let changes = diff(&base, &now);
        let fields: Vec<_> = changes[0].diffs.iter().map(|d| d.field.as_str()).collect();
        assert_eq!(fields, ["info.folders", "info.histories"]);
        // The serialised fields of `LibraryInfo`: a new one is compared by
        // the generic walk above; this list makes the addition visible.
        let v = serde_json::to_value(plain_info()).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "folders",
                "histories",
                "playlists",
                "provenance",
                "schema_version",
                "smart_playlists",
                "source",
                "tracks"
            ]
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
