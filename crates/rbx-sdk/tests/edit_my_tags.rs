//! `edit_my_tags` on fixture libraries: Replace, Add and Remove with the
//! fixture's Situation tags, read back through the rows and the track's
//! details; the same set again (nothing written, the counter as it was);
//! no tags; an unknown id, a category and a deleted tag on each operation,
//! refused with upstream's message and the copy's bytes as they were; the
//! id refusals and the target guards; the numbering per tag; what an edit
//! may change (other tracks' memberships, the catalog, the track's row, the
//! share folder); the path map; tags the catalog does not list, and two
//! tags of one name. After every write the copy is reopened and
//! `quick_check` passes. Feature `write`; every library is generated in a
//! temp folder.
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod edit_common;

use std::collections::BTreeMap;
use std::fs;

use edit_common::{
    edit_granted, edit_my_tags, library, rows_by_id, tables_but, tag_edit, tags_edited,
    tags_refused, Lib,
};
use rbl_db::fixture::{MY_TAG_CATEGORY, MY_TAG_PEAK, MY_TAG_WARM_UP};
use rbx_sdk::testing::{fixture_sql, LibrarySpec};
use rbx_sdk::{
    EditRefusalReason, LibraryCopy, MyTagOp, MyTagRef, MyTagsOutcome, EDIT_SCHEMA_VERSION,
};

/// "Deep Current", no My Tag.
const TRACK: &str = "10001";
/// "Night Shift", no My Tag: the other track.
const OTHER: &str = "10002";
const PEAK: &str = MY_TAG_PEAK;
const WARM_UP: &str = MY_TAG_WARM_UP;
const SITUATION: &str = MY_TAG_CATEGORY;

const STAMP: &str = "'2026-01-01 00:00:00.000 +00:00'";

fn peak() -> MyTagRef {
    tag_ref(PEAK, "Peak", "Situation")
}

fn warm_up() -> MyTagRef {
    tag_ref(WARM_UP, "Warm-up", "Situation")
}

fn tag_ref(id: &str, name: &str, category: &str) -> MyTagRef {
    MyTagRef {
        id: id.into(),
        name: name.into(),
        category: category.into(),
    }
}

/// The library still opens: a fresh private copy passes `quick_check`.
fn still_opens(lib: &Lib) -> LibraryCopy {
    let copy = lib.copy();
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    copy
}

/// The `djmdSongMyTag` rows of `track`, by row id.
fn song_rows(
    copy: &LibraryCopy,
    track: &str,
) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    rows_by_id(copy, "djmdSongMyTag")
        .into_iter()
        .filter(|(_, r)| r["ContentID"].as_deref() == Some(track))
        .collect()
}

/// The live `djmdSongMyTag` rows of `track`: (tag, `TrackNo`), sorted.
fn live_memberships(copy: &LibraryCopy, track: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = song_rows(copy, track)
        .into_values()
        .filter(|r| r["rb_local_deleted"].as_deref() == Some("0"))
        .map(|r| (r["MyTagID"].clone().unwrap(), r["TrackNo"].clone().unwrap()))
        .collect();
    out.sort();
    out
}

/// `agentRegistry` by `registry_id`.
fn registry(copy: &LibraryCopy) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
    let key = t.columns.iter().position(|c| c == "registry_id").unwrap();
    t.rows
        .iter()
        .map(|r| {
            (
                r[key].clone().unwrap(),
                t.columns.iter().cloned().zip(r.iter().cloned()).collect(),
            )
        })
        .collect()
}

/// `agentRegistry.localUpdateCount`.
fn counter(copy: &LibraryCopy) -> i64 {
    registry(copy)["localUpdateCount"]["int_1"]
        .as_deref()
        .unwrap()
        .parse()
        .unwrap()
}

/// One step: the operation, the tags, the track's tags before and after,
/// and upstream's count.
type Step<'a> = (MyTagOp, &'a [&'a str], Vec<MyTagRef>, Vec<MyTagRef>, usize);

/// The three operations, then the same tags again in each, with a check
/// after every step: the outcome, the track's details, its live rows
/// (numbered on per tag after the other track's), the other track's rows,
/// every table but the memberships and the registry, and the counter.
#[test]
fn replace_add_and_remove_are_written_and_read_back() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let start = lib.copy();
    let skip = ["djmdSongMyTag", "agentRegistry"];
    let others = tables_but(&start, &skip);
    assert!(
        rows_by_id(&start, "djmdSongMyTag").is_empty(),
        "none tagged"
    );
    drop(start);

    // The other track first: Peak, number 1 of Peak's list.
    let e = tags_edited(edit_my_tags(
        &lib.master,
        OTHER,
        &tag_edit(MyTagOp::Add, &[PEAK]),
        &options,
    ));
    assert!(e.changed);
    let copy = still_opens(&lib);
    assert_eq!(live_memberships(&copy, OTHER), [(PEAK.into(), "1".into())]);
    let other_rows = song_rows(&copy, OTHER);
    drop(copy);

    let steps: [Step<'_>; 6] = [
        (MyTagOp::Add, &[PEAK], vec![], vec![peak()], 1),
        (
            MyTagOp::Add,
            &[WARM_UP, WARM_UP, PEAK],
            vec![peak()],
            vec![peak(), warm_up()],
            1,
        ),
        (
            MyTagOp::Remove,
            &[PEAK],
            vec![peak(), warm_up()],
            vec![warm_up()],
            1,
        ),
        (MyTagOp::Replace, &[PEAK], vec![warm_up()], vec![peak()], 2),
        (
            MyTagOp::Replace,
            &[WARM_UP, PEAK],
            vec![peak()],
            vec![peak(), warm_up()],
            1,
        ),
        (MyTagOp::Replace, &[], vec![peak(), warm_up()], vec![], 2),
    ];
    for (op, tags, before, after, rows) in steps {
        let start = lib.copy();
        let counted = counter(&start);
        drop(start);
        let e = tags_edited(edit_my_tags(
            &lib.master,
            TRACK,
            &tag_edit(op, tags),
            &options,
        ));
        let given: Vec<String> = tags.iter().map(ToString::to_string).collect();
        assert_eq!(e.schema_version, EDIT_SCHEMA_VERSION);
        assert_eq!((e.id.as_str(), e.title.as_str()), (TRACK, "Deep Current"));
        assert_eq!((e.field.as_str(), e.op, &e.tags), ("my_tags", op, &given));
        assert!(e.changed, "{op} {tags:?}");
        assert_eq!((&e.before, &e.after), (&before, &after), "{op} {tags:?}");
        assert_eq!(e.rows, rows, "{op} {tags:?}");
        assert_eq!(
            e.stored_path,
            "/library-prefix/music/alpha/deep-current.mp3"
        );
        assert_eq!(e.local_path, e.stored_path);
        assert_eq!((e.mapped, e.overridden_checks.clone()), (None, None));

        let copy = still_opens(&lib);
        assert_eq!(copy.track(TRACK).unwrap().my_tags, after, "{op} {tags:?}");
        let live: Vec<String> = live_memberships(&copy, TRACK)
            .into_iter()
            .map(|(tag, _)| tag)
            .collect();
        let mut want: Vec<String> = after.iter().map(|t| t.id.clone()).collect();
        want.sort();
        assert_eq!(live, want, "{op} {tags:?}");
        assert!(counter(&copy) > counted, "{op} {tags:?}: the counter moved");
        assert_eq!(song_rows(&copy, OTHER), other_rows, "{op} {tags:?}");
        assert_eq!(tables_but(&copy, &skip), others, "{op} {tags:?}");
    }

    // Each new membership goes at the end of its tag's live list: Peak's
    // other live row (the other track's) is number 1, so 10001's Peak rows
    // were all number 2; Warm-up had none, so 1.
    let copy = lib.copy();
    for row in song_rows(&copy, TRACK).values() {
        let want = if row["MyTagID"].as_deref() == Some(PEAK) {
            "2"
        } else {
            "1"
        };
        assert_eq!(row["TrackNo"].as_deref(), Some(want), "{row:?}");
        assert_eq!(row["rb_local_deleted"].as_deref(), Some("1"), "{row:?}");
    }
    assert_eq!(
        song_rows(&copy, TRACK).len(),
        4,
        "rows are tombstoned, never removed"
    );

    // The outcome as JSON.
    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &[WARM_UP]),
        &options,
    ));
    let json = serde_json::to_value(MyTagsOutcome::Edited(e)).unwrap();
    assert_eq!(json["status"], "edited");
    assert_eq!(json["field"], "my_tags");
    assert_eq!(json["op"], "add");
    assert_eq!(json["tags"], serde_json::json!([WARM_UP]));
    assert_eq!(json["before"], serde_json::json!([]));
    assert_eq!(
        json["after"],
        serde_json::json!([{ "id": WARM_UP, "name": "Warm-up", "category": "Situation" }])
    );
    assert_eq!(json["rows"], 1);
    assert!(json.get("mapped").is_none());
}

/// A set the track already has, whichever way it is asked for: `changed:
/// false`, no row written, and the copy's bytes as they were (so every
/// table, the counter included, and the share folder).
#[test]
fn the_same_set_again_writes_nothing() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &[PEAK]),
        &options,
    ));
    let before = lib.state();
    let cases: [(MyTagOp, &[&str]); 7] = [
        (MyTagOp::Replace, &[PEAK]),
        (MyTagOp::Replace, &[PEAK, PEAK]),
        (MyTagOp::Add, &[PEAK]),
        (MyTagOp::Add, &[]),
        (MyTagOp::Remove, &[WARM_UP]),
        (MyTagOp::Remove, &[]),
        (MyTagOp::Remove, &[WARM_UP, WARM_UP]),
    ];
    for (op, tags) in cases {
        let e = tags_edited(edit_my_tags(
            &lib.master,
            TRACK,
            &tag_edit(op, tags),
            &options,
        ));
        assert!(!e.changed, "{op} {tags:?}");
        assert_eq!(e.rows, 0, "{op} {tags:?}");
        assert_eq!((&e.before, &e.after), (&vec![peak()], &vec![peak()]));
        assert_eq!(lib.state(), before, "{op} {tags:?}");
        still_opens(&lib);
    }
    // A track with none, cleared: nothing written either.
    let e = tags_edited(edit_my_tags(
        &lib.master,
        OTHER,
        &tag_edit(MyTagOp::Replace, &[]),
        &options,
    ));
    assert!(!e.changed);
    assert_eq!((e.rows, e.before, e.after), (0, vec![], vec![]));
    assert_eq!(lib.state(), before);
    still_opens(&lib);
}

/// Every refusal leaves the copy's bytes as they were: a tag upstream
/// refuses (an unknown id, the category, a deleted tag, an empty or padded
/// id), alone or beside a good one, on each operation, with upstream's
/// message; a track that is not live, or an id not in its own decimal
/// spelling. A refused tag does not stop the next edit.
#[test]
fn refusals_change_nothing() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    fixture_sql(
        &lib.master,
        &format!(
            "INSERT INTO djmdMyTag (ID, Seq, Name, Attribute, ParentID, UUID, rb_local_deleted, \
             created_at, updated_at) VALUES ('700009', 3, 'Gone', 0, '{SITUATION}', 'gone', 1, \
             {STAMP}, {STAMP});"
        ),
    )
    .unwrap();
    tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &[PEAK]),
        &options,
    ));
    let before = lib.state();
    for bad in ["424242", SITUATION, "700009", "", " 700002", "700002 "] {
        for op in MyTagOp::ALL {
            for tags in [vec![bad], vec![WARM_UP, bad]] {
                let r = tags_refused(edit_my_tags(
                    &lib.master,
                    TRACK,
                    &tag_edit(op, &tags),
                    &options,
                ));
                assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{}", r.message);
                assert_eq!(r.message, format!("no My Tag {bad}"), "{op} {tags:?}");
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
                assert_eq!(
                    (r.id.as_str(), r.field.as_str(), r.op),
                    (TRACK, "my_tags", op)
                );
                let given: Vec<String> = tags.iter().map(ToString::to_string).collect();
                assert_eq!(r.tags, given);
                assert_eq!(lib.state(), before, "{op} {tags:?}");
            }
        }
    }
    for (id, says) in [
        ("424242", "no live track has the id `424242`"),
        ("0", "no live track has the id `0`"),
        ("", "is not a number"),
        (" 10001", "is not a number"),
        ("010001", "is not a number"),
    ] {
        // The track is looked up before the tags: an unknown tag too.
        let r = tags_refused(edit_my_tags(
            &lib.master,
            id,
            &tag_edit(MyTagOp::Add, &[PEAK, "424242"]),
            &options,
        ));
        assert_eq!(
            r.reason,
            EditRefusalReason::NotFound,
            "{id:?}: {}",
            r.message
        );
        assert!(r.message.contains(says), "{id:?}: {}", r.message);
        assert_eq!(lib.state(), before, "{id:?}");
    }
    // A refused tag does not stop the next edit.
    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &[WARM_UP]),
        &options,
    ));
    assert!(e.changed);
    assert_eq!(e.after, [peak(), warm_up()]);
    still_opens(&lib);
}

/// The target guards, as for the other edits: a library in use (each
/// sidecar file of the database), two hard links, a link, a folder,
/// nothing there. Each refused before anything is written.
#[test]
fn the_target_guards_and_a_library_in_use() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let folder = lib.folder();
    let before = lib.state();
    let edit = tag_edit(MyTagOp::Add, &[PEAK]);
    for name in ["master.db-wal", "master.db-shm", "master.db-journal"] {
        fs::write(folder.join(name), b"").unwrap();
        let r = tags_refused(edit_my_tags(&lib.master, TRACK, &edit, &options));
        assert_eq!(
            r.reason,
            EditRefusalReason::NotAtRest,
            "{name}: {}",
            r.message
        );
        assert!(r.message.contains(name), "{}", r.message);
        fs::remove_file(folder.join(name)).unwrap();
        assert_eq!(lib.state(), before, "{name}");
    }
    let link = lib.root.path().join("hard.db");
    fs::hard_link(&lib.master, &link).unwrap();
    let r = tags_refused(edit_my_tags(&lib.master, TRACK, &edit, &options));
    assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
    assert!(r.message.contains("2 hard links"), "{}", r.message);
    fs::remove_file(&link).unwrap();
    let elsewhere = lib.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let linked = elsewhere.join("master.db");
    std::os::unix::fs::symlink(&lib.master, &linked).unwrap();
    for target in [linked, elsewhere.clone(), elsewhere.join("none.db")] {
        let r = tags_refused(edit_my_tags(&target, TRACK, &edit, &options));
        assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// What a My Tag edit may change: the track's `djmdSongMyTag` rows and the
/// update counter (its `int_1` and `updated_at`). Not the catalog, the
/// track's row (its comment included), another track's memberships, any
/// other registry row, the share folder or anything else in the library's
/// folder.
#[test]
fn only_what_a_my_tag_edit_may_change_changes() {
    let lib = library(&LibrarySpec::default());
    fs::create_dir_all(lib.share.join("PIONEER/Artwork")).unwrap();
    fs::write(lib.share.join("PIONEER/Artwork/keep.jpg"), b"art").unwrap();
    let share = edit_common::files_under(&lib.share);
    let options = edit_granted(None);
    tags_edited(edit_my_tags(
        &lib.master,
        OTHER,
        &tag_edit(MyTagOp::Add, &[PEAK, WARM_UP]),
        &options,
    ));
    for (op, tags) in [
        (MyTagOp::Add, &[PEAK][..]),
        (MyTagOp::Replace, &[WARM_UP][..]),
        (MyTagOp::Remove, &[WARM_UP][..]),
    ] {
        let start = lib.copy();
        let skip = ["djmdSongMyTag", "agentRegistry"];
        let others = tables_but(&start, &skip);
        let registry_before = registry(&start);
        let other_rows = song_rows(&start, OTHER);
        let catalog = start.my_tags().unwrap();
        drop(start);
        assert!(
            tags_edited(edit_my_tags(
                &lib.master,
                TRACK,
                &tag_edit(op, tags),
                &options
            ))
            .changed
        );
        let copy = still_opens(&lib);
        assert_eq!(tables_but(&copy, &skip), others, "{op}");
        assert_eq!(song_rows(&copy, OTHER), other_rows, "{op}");
        assert_eq!(copy.my_tags().unwrap(), catalog, "{op}");
        let registry_after = registry(&copy);
        for (key, row) in &registry_after {
            if key == "localUpdateCount" {
                let moved: Vec<&String> = row
                    .keys()
                    .filter(|c| row[*c] != registry_before[key][*c])
                    .collect();
                assert_eq!(moved, ["int_1", "updated_at"], "{op}");
            } else {
                assert_eq!(row, &registry_before[key], "{op}: {key}");
            }
        }
        assert_eq!(edit_common::files_under(&lib.share), share, "{op}");
        let mut names: Vec<String> = fs::read_dir(lib.folder())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["master.db", "share"], "{op}");
    }
}

/// The path map gives the outcome's local path, as the library reads give
/// it; without one, `mapped` is absent.
#[test]
fn the_path_map_gives_the_local_path() {
    let lib = library(&LibrarySpec::default());
    let map = format!("/library-prefix/music={}", lib.audio.display());
    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &[PEAK]),
        &edit_granted(Some(&map)),
    ));
    assert_eq!(
        e.local_path,
        lib.audio.join("alpha/deep-current.mp3").to_string_lossy()
    );
    assert_eq!(e.mapped, Some(true));
    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &[WARM_UP]),
        &edit_granted(None),
    ));
    assert_eq!(e.local_path, "/library-prefix/music/alpha/deep-current.mp3");
    assert_eq!(e.mapped, None);
}

/// Tags the catalog does not list, as only a hand-edited library has them:
/// a membership of a deleted tag (kept by Add and Remove, taken off by
/// Replace, as upstream does), and a live tag whose category is gone
/// (upstream takes it: it checks the tag's own row). Each is listed by its
/// id, after the catalog's, with an empty name and category; the track's
/// details name only the catalog's. Two tags of one name stay two, by id.
#[test]
fn tags_the_catalog_does_not_list_and_two_of_one_name() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    fixture_sql(
        &lib.master,
        &format!(
            "INSERT INTO djmdMyTag (ID, Seq, Name, Attribute, ParentID, UUID, rb_local_deleted, \
             created_at, updated_at) VALUES \
             ('700009', 3, 'Gone', 0, '{SITUATION}', 'gone', 1, {STAMP}, {STAMP}), \
             ('700010', 1, 'Orphan', 0, '700099', 'orphan', 0, {STAMP}, {STAMP}), \
             ('700011', 4, 'Peak', 0, '{SITUATION}', 'peak-2', 0, {STAMP}, {STAMP}); \
             INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, rb_local_deleted, \
             rb_local_usn, created_at, updated_at) VALUES ('kept-gone', '700009', '{TRACK}', 1, \
             'kept-gone', 0, 1, {STAMP}, {STAMP});"
        ),
    )
    .unwrap();
    let gone = tag_ref("700009", "", "");
    let orphan = tag_ref("700010", "", "");
    let peak_2 = tag_ref("700011", "Peak", "Situation");

    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Add, &["700010", PEAK]),
        &options,
    ));
    assert_eq!(e.before, std::slice::from_ref(&gone));
    assert_eq!(e.after, [peak(), gone.clone(), orphan.clone()]);
    assert_eq!(e.rows, 2);
    let copy = still_opens(&lib);
    assert_eq!(copy.track(TRACK).unwrap().my_tags, [peak()]);
    drop(copy);

    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Remove, &["700010"]),
        &options,
    ));
    assert_eq!(e.after, [peak(), gone.clone()]);

    // Replace: the deleted tag's membership goes too. Both Peaks, by id.
    let e = tags_edited(edit_my_tags(
        &lib.master,
        TRACK,
        &tag_edit(MyTagOp::Replace, &["700011", PEAK]),
        &options,
    ));
    assert_eq!(e.before, [peak(), gone]);
    assert_eq!(e.after, [peak(), peak_2.clone()]);
    assert_eq!(e.rows, 2, "the deleted tag's row off, the second Peak on");
    let copy = still_opens(&lib);
    assert_eq!(copy.track(TRACK).unwrap().my_tags, [peak(), peak_2]);
    assert_eq!(
        live_memberships(&copy, TRACK),
        [
            (PEAK.to_string(), "1".to_string()),
            ("700011".to_string(), "1".to_string())
        ]
    );
}
