//! Library reads on fixture libraries (`testing::fixture_library`), each in
//! its own temp folder. Needs the feature `rekordbox`.
//!
//! The installed-library refusal is `tests/library_installed.rs`: it sets
//! `RBXPORT_OPTIONS`, so it is its own test binary.
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::panic
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rbx_sdk::library::{
    AnalysisState, CueSummary, PlaylistKind, PlaylistNode, PlaylistRef, TrackDetails, TrackOutcome,
    TrackSummary,
};
use rbx_sdk::tags::AudioFormat;
use rbx_sdk::testing::{fixture_library, ids, LibrarySpec, TrackSpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    ErrorKind, LibraryCopy, LibraryError, LibraryOptions, PathMap, SearchField, SortKey,
    TrackQuery, TrackSource, LIBRARY_SCHEMA_VERSION,
};

fn options() -> LibraryOptions {
    LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    }
}

fn options_with_map(spec: &str) -> LibraryOptions {
    LibraryOptions {
        path_map: PathMap::parse(spec).unwrap(),
        ..options()
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    master: PathBuf,
    spec: LibrarySpec,
}

fn fixture() -> Fixture {
    fixture_with(LibrarySpec::default())
}

fn fixture_with(spec: LibrarySpec) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &spec).unwrap();
    Fixture { dir, master, spec }
}

fn open(f: &Fixture) -> LibraryCopy {
    LibraryCopy::open(&f.master, &options()).unwrap()
}

/// Upstream's own index of the same library, opened and loaded directly, as
/// the reference every query is compared against.
struct Direct {
    // Held so the connection outlives the index's lazy reads.
    _db: rbl_db::Library,
    index: rbl_index::Library,
}

fn direct(f: &Fixture) -> Direct {
    let location = rbl_db::LibraryLocation {
        master_db: f.master.clone(),
        share_root: f.dir.path().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    let (index, _) = rbl_index::load(&db).unwrap();
    Direct { _db: db, index }
}

fn ids_of(page: &rbx_sdk::TrackPage) -> Vec<String> {
    page.tracks.iter().map(|t| t.id.clone()).collect()
}

fn id_of(index: usize) -> String {
    (10_000 + index).to_string()
}

fn ids_at(indexes: &[usize]) -> Vec<String> {
    indexes.iter().map(|&i| id_of(i)).collect()
}

fn query(f: impl FnOnce(&mut TrackQuery)) -> TrackQuery {
    let mut q = TrackQuery::default();
    f(&mut q);
    q
}

fn rows_ids(d: &Direct, rows: &[u32]) -> Vec<String> {
    rows.iter()
        .map(|&r| d.index.ids[r as usize].to_string())
        .collect()
}

// ---------------------------------------------------------------- source

/// Every file under `dir`: relative path, length, mtime and bytes.
fn snapshot(dir: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>, Vec<u8>)> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<(PathBuf, u64, Option<SystemTime>, Vec<u8>)>) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let rel = path.strip_prefix(root).unwrap().to_path_buf();
            if meta.is_dir() {
                out.push((rel, 0, None, Vec::new()));
                walk(root, &path, out);
            } else {
                out.push((
                    rel,
                    meta.len(),
                    meta.modified().ok(),
                    fs::read(&path).unwrap(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Every query kind once, so "after every query" means all of them.
fn exercise(copy: &LibraryCopy) {
    for key in SortKey::ALL {
        for descending in [false, true] {
            copy.tracks(&query(|q| {
                q.sort = *key;
                q.descending = descending;
            }))
            .unwrap();
        }
    }
    for field in SearchField::ALL {
        copy.tracks(&query(|q| {
            q.search = Some("a".into());
            q.search_field = *field;
        }))
        .unwrap();
    }
    for source in [
        TrackSource::Playlist(ids::WARM_UP.into()),
        TrackSource::Playlist(ids::SETS.into()),
        TrackSource::Playlist(ids::FAST.into()),
        TrackSource::History(ids::HISTORY_ONE.into()),
    ] {
        copy.tracks(&query(|q| q.source = source.clone())).unwrap();
    }
    for i in 0..12 {
        copy.track(&id_of(i)).unwrap();
    }
    let _ = copy.playlists(true);
    let _ = copy.histories(true);
    let _ = copy.info();
}

#[test]
fn the_source_is_untouched_by_open_every_query_and_drop() {
    let f = fixture();
    let before = snapshot(f.dir.path());
    assert!(before.iter().any(|(p, ..)| p.ends_with("master.db")));

    let copy = open(&f);
    assert_eq!(snapshot(f.dir.path()), before, "after open");
    exercise(&copy);
    assert_eq!(snapshot(f.dir.path()), before, "after every query");
    drop(copy);
    assert_eq!(snapshot(f.dir.path()), before, "after drop");
}

#[test]
fn a_wal_beside_the_source_is_copied_and_left_as_it_was() {
    let f = fixture();
    // Make a WAL that holds a change the main file does not: a writer that
    // stays open (so nothing is checkpointed) while its files are copied.
    let location = rbl_db::LibraryLocation {
        master_db: f.master.clone(),
        share_root: f.dir.path().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let writer = rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite).unwrap();
    writer
        .connection()
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             UPDATE djmdContent SET Title = 'Only In The Wal' WHERE ID = '10000';",
        )
        .unwrap();
    let source_dir = tempfile::tempdir().unwrap();
    let source = source_dir.path().join("wal-library.db");
    fs::copy(&f.master, &source).unwrap();
    let wal = {
        let mut p = f.master.clone().into_os_string();
        p.push("-wal");
        PathBuf::from(p)
    };
    assert!(wal.is_file(), "the writer's WAL exists");
    let mut source_wal = source.clone().into_os_string();
    source_wal.push("-wal");
    fs::copy(&wal, &source_wal).unwrap();
    drop(writer);

    let before = snapshot(source_dir.path());
    assert_eq!(before.len(), 2, "the database and its WAL only");
    let copy = LibraryCopy::open(&source, &options()).unwrap();
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    assert_eq!(page.tracks[0].title, "Only In The Wal");
    assert_eq!(
        copy.track("10000").unwrap().summary.title,
        "Only In The Wal"
    );
    exercise(&copy);
    drop(copy);
    assert_eq!(
        snapshot(source_dir.path()),
        before,
        "source and WAL as they were"
    );

    // The same library without its WAL does not hold the change.
    let bare_dir = tempfile::tempdir().unwrap();
    let bare = bare_dir.path().join("bare.db");
    fs::copy(&source, &bare).unwrap();
    let copy = LibraryCopy::open(&bare, &options()).unwrap();
    assert_eq!(copy.track("10000").unwrap().summary.title, "Sunrise Groove");
}

#[cfg(unix)]
#[test]
fn a_read_only_source_opens_and_stays_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    fs::set_permissions(&f.master, fs::Permissions::from_mode(0o400)).unwrap();
    let before = snapshot(f.dir.path());
    let copy = open(&f);
    assert_eq!(copy.info().tracks, 12);
    exercise(&copy);
    drop(copy);
    assert_eq!(snapshot(f.dir.path()), before);
    let mode = fs::metadata(&f.master).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o400);
}

#[test]
fn the_temp_copy_is_private_and_removed_on_drop() {
    let f = fixture();
    let copy = open(&f);
    let folder = copy.temp_folder().to_path_buf();
    assert!(folder.is_dir());
    assert_ne!(folder, f.dir.path());
    assert!(!folder.starts_with(f.dir.path()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        let mut files = 0;
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                files += 1;
                assert_eq!(mode(&path), 0o600, "{}", path.display());
            }
        }
        assert!(files >= 1);
    }
    exercise(&copy);
    drop(copy);
    assert!(!folder.exists(), "the temp folder is gone");
}

// -------------------------------------------------------------- failures

#[test]
fn open_failures() {
    let f = fixture();
    let missing = f.dir.path().join("none.db");
    let err = LibraryCopy::open(&missing, &options()).unwrap_err();
    assert!(matches!(err, LibraryError::NotFound(_)), "{err}");
    assert_eq!(err.info().kind, ErrorKind::NotFound);

    let junk = f.dir.path().join("junk.db");
    fs::write(
        &junk,
        (0..9000_u32).map(|i| (i % 251) as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    let err = LibraryCopy::open(&junk, &options()).unwrap_err();
    assert_eq!(err.info().kind, ErrorKind::Unreadable, "{err}");

    let wrong = LibraryOptions {
        passphrase: Some("not the passphrase".into()),
        ..LibraryOptions::default()
    };
    let err = LibraryCopy::open(&f.master, &wrong).unwrap_err();
    assert_eq!(err.info().kind, ErrorKind::Unreadable, "{err}");

    // rekordbox's own passphrase is not the fixture's.
    let err = LibraryCopy::open(&f.master, &LibraryOptions::default()).unwrap_err();
    assert_eq!(err.info().kind, ErrorKind::Unreadable, "{err}");

    let err = LibraryCopy::open(f.dir.path(), &options()).unwrap_err();
    assert_eq!(err.info().kind, ErrorKind::Unreadable, "{err}");
}

// -------------------------------------------------------------- queries

#[test]
fn info_counts() {
    let f = fixture();
    let copy = open(&f);
    let info = copy.info();
    assert_eq!(info.schema_version, LIBRARY_SCHEMA_VERSION);
    assert_eq!(info.source, f.master.display().to_string());
    assert_eq!(info.tracks, 12);
    assert_eq!(info.playlists, 3);
    assert_eq!(info.folders, 2);
    assert_eq!(info.smart_playlists, 1);
    assert_eq!(info.histories, 2);
    assert_eq!(info.provenance.sdk_version, rbx_sdk::SDK_VERSION);
    assert_eq!(info.provenance.upstream_tag, rbx_sdk::UPSTREAM_TAG);
}

#[test]
fn the_collection_has_twelve_tracks_in_library_order() {
    let f = fixture();
    let copy = open(&f);
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    assert_eq!(page.total, 12);
    assert_eq!(ids_of(&page), ids_at(&(0..12).collect::<Vec<_>>()));
    let positions: Vec<u32> = page.tracks.iter().map(|t| t.position).collect();
    assert_eq!(positions, (1..=12).collect::<Vec<u32>>());
}

/// The upstream column each key is meant to read, written out here
/// independently of the SDK's own mapping.
fn upstream_column(key: SortKey) -> rbl_index::SortColumn {
    use rbl_index::SortColumn as C;
    match key {
        SortKey::Position => C::TrackNo,
        SortKey::Title => C::Title,
        SortKey::Artist => C::Artist,
        SortKey::Album => C::Album,
        SortKey::Genre => C::Genre,
        SortKey::Label => C::Label,
        SortKey::Comment => C::Comment,
        SortKey::Key => C::Key,
        SortKey::KeyCamelot => C::KeyCamelot,
        SortKey::Bpm => C::Bpm,
        SortKey::Duration => C::Duration,
        SortKey::Rating => C::Rating,
        SortKey::PlayCount => C::PlayCount,
        SortKey::DateAdded => C::DateAdded,
        SortKey::ReleaseDate => C::ReleaseDate,
        SortKey::Size => C::Size,
        SortKey::Year => C::Year,
        SortKey::SampleRate => C::SampleRate,
        SortKey::Bitrate => C::Bitrate,
        SortKey::Color => C::Color,
        SortKey::FileName => C::FileName,
        SortKey::Location => C::Location,
        SortKey::Composer => C::Composer,
        SortKey::AlbumArtist => C::AlbumArtist,
        SortKey::Remixer => C::Remixer,
        SortKey::OriginalArtist => C::OriginalArtist,
        SortKey::MixName => C::MixName,
        SortKey::DiscNumber => C::DiscNo,
        SortKey::TrackNumber => C::TrackNumber,
        SortKey::FileType => C::FileType,
        SortKey::BitDepth => C::BitDepth,
        SortKey::Lyricist => C::Lyricist,
        SortKey::DateCreated => C::DateCreated,
        SortKey::PublishTrackInfo => C::PublishTrackInfo,
        SortKey::Message => C::Message,
    }
}

#[test]
fn sort_keys_cover_every_upstream_column() {
    let mapped: std::collections::HashSet<_> =
        SortKey::ALL.iter().map(|&k| upstream_column(k)).collect();
    for column in rbl_index::SortColumn::ALL {
        assert!(mapped.contains(&column), "{column:?} has no SortKey");
    }
    assert_eq!(SortKey::ALL.len(), rbl_index::SortColumn::ALL.len());
}

fn direct_sorted(d: &Direct, key: SortKey, descending: bool) -> Vec<String> {
    let view = d.index.open_view(&rbl_index::ViewSpec {
        source: rbl_index::TrackSource::Collection,
        sort: upstream_column(key),
        descending,
        query: String::new(),
        filter: rbl_index::TrackFilter::default(),
    });
    rows_ids(d, &view.rows)
}

#[test]
fn every_sort_key_matches_upstream_in_both_directions() {
    let f = fixture();
    let copy = open(&f);
    let d = direct(&f);
    for key in SortKey::ALL {
        for descending in [false, true] {
            let page = copy
                .tracks(&query(|q| {
                    q.sort = *key;
                    q.descending = descending;
                }))
                .unwrap();
            assert_eq!(page.total, 12, "{key}");
            assert_eq!(
                ids_of(&page),
                direct_sorted(&d, *key, descending),
                "{key} descending={descending}"
            );
        }
    }
}

#[test]
fn hand_written_sort_orders_with_ties_in_library_order() {
    let f = fixture();
    let copy = open(&f);
    let order = |key: SortKey| ids_of(&copy.tracks(&query(|q| q.sort = key)).unwrap());
    // Titles, case-folded.
    assert_eq!(
        order(SortKey::Title),
        ids_at(&[3, 4, 5, 1, 6, 7, 9, 2, 10, 8, 0, 11])
    );
    // Two tracks by Alpha and two by Echo keep library order.
    assert_eq!(order(SortKey::Artist), ids_at(&(0..12).collect::<Vec<_>>()));
    // Tracks 0 and 1 share 128.00.
    assert_eq!(
        order(SortKey::Bpm),
        ids_at(&[8, 3, 4, 9, 5, 6, 11, 0, 1, 2, 10, 7])
    );
    // Names alphabetically, a Camelot code before letters, no key last.
    assert_eq!(
        order(SortKey::Key),
        ids_at(&[5, 1, 6, 0, 10, 9, 4, 7, 11, 2, 3, 8])
    );
    assert_eq!(
        order(SortKey::Duration),
        ids_at(&(0..12).collect::<Vec<_>>())
    );
    assert_eq!(
        order(SortKey::DateAdded),
        ids_at(&(0..12).collect::<Vec<_>>())
    );
    // The tag's track number (1 + index % 5), not the `#` column.
    assert_eq!(
        order(SortKey::TrackNumber),
        ids_at(&[0, 5, 10, 1, 6, 11, 2, 7, 3, 8, 4, 9])
    );
    // The path, so track 1 (`deep-current`) comes before track 0
    // (`sunrise-groove`) in the same folder, and the Windows path is last.
    assert_eq!(
        order(SortKey::Location),
        ids_at(&[1, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11])
    );
    // Descending is the whole order reversed.
    let desc = ids_of(
        &copy
            .tracks(&query(|q| {
                q.sort = SortKey::Bpm;
                q.descending = true;
            }))
            .unwrap(),
    );
    let mut asc = order(SortKey::Bpm);
    asc.reverse();
    assert_eq!(desc, asc);
}

#[test]
fn every_search_field_matches_upstream() {
    let f = fixture();
    let copy = open(&f);
    let d = direct(&f);
    let terms: [(SearchField, rbl_index::SearchField, &str); 14] = [
        (SearchField::All, rbl_index::SearchField::All, "lab"),
        (SearchField::Title, rbl_index::SearchField::Title, "night"),
        (SearchField::Artist, rbl_index::SearchField::Artist, "alpha"),
        (SearchField::Album, rbl_index::SearchField::Album, "embers"),
        (SearchField::Genre, rbl_index::SearchField::Genre, "house"),
        (SearchField::Year, rbl_index::SearchField::Year, "2004"),
        (SearchField::Bpm, rbl_index::SearchField::Bpm, "128"),
        (
            SearchField::Composer,
            rbl_index::SearchField::Composer,
            "co",
        ),
        (
            SearchField::AlbumArtist,
            rbl_index::SearchField::AlbumArtist,
            "aa",
        ),
        (SearchField::Remixer, rbl_index::SearchField::Remixer, "re"),
        (SearchField::Label, rbl_index::SearchField::Label, "lab"),
        (
            SearchField::Comment,
            rbl_index::SearchField::Comment,
            "comment",
        ),
        (
            SearchField::OriginalArtist,
            rbl_index::SearchField::OriginalArtist,
            "oa",
        ),
        (SearchField::MixName, rbl_index::SearchField::MixName, "mix"),
    ];
    assert_eq!(terms.len(), SearchField::ALL.len());
    for (field, upstream, term) in terms {
        let spec = rbl_index::ViewSpec {
            source: rbl_index::TrackSource::Collection,
            sort: rbl_index::SortColumn::TrackNo,
            descending: false,
            query: term.into(),
            filter: rbl_index::TrackFilter::default(),
        };
        let expected = rows_ids(&d, &d.index.open_view_scoped(&spec, upstream).rows);
        assert!(!expected.is_empty(), "{field}: `{term}` finds something");
        let page = copy
            .tracks(&query(|q| {
                q.search = Some(term.into());
                q.search_field = field;
            }))
            .unwrap();
        assert_eq!(ids_of(&page), expected, "{field}");
        assert_eq!(page.total, expected.len(), "{field}");
    }
}

#[test]
fn search_is_scoped_case_folded_and_empty_when_nothing_matches() {
    // Track 3's title holds the word that is track 5 and 6's artist.
    let mut spec = LibrarySpec::default();
    spec.tracks[3].title = "Echo Chamber".into();
    let f = fixture_with(spec);
    let copy = open(&f);
    let search = |term: &str, field: SearchField| {
        copy.tracks(&query(|q| {
            q.search = Some(term.into());
            q.search_field = field;
        }))
        .unwrap()
    };
    assert_eq!(
        ids_of(&search("echo", SearchField::All)),
        ids_at(&[3, 5, 6])
    );
    assert_eq!(
        ids_of(&search("echo", SearchField::Artist)),
        ids_at(&[5, 6])
    );
    assert_eq!(ids_of(&search("echo", SearchField::Title)), ids_at(&[3]));
    // Case-folded, in the query and in the library.
    assert_eq!(
        ids_of(&search("ECHO", SearchField::Artist)),
        ids_at(&[5, 6])
    );
    assert_eq!(
        ids_of(&search("sunrise GROOVE", SearchField::Title)),
        ids_at(&[0])
    );
    // A whole-number BPM and an exact one.
    assert_eq!(ids_of(&search("128", SearchField::Bpm)), ids_at(&[0, 1]));
    assert_eq!(ids_of(&search("125.01", SearchField::Bpm)), ids_at(&[6]));
    // Nothing matches: an empty page, total 0.
    let none = search("zzzzzz", SearchField::All);
    assert_eq!(none.total, 0);
    assert_eq!(none.tracks.first(), None);
    // A blank search is no search.
    assert_eq!(search("   ", SearchField::All).total, 12);
}

#[test]
fn sources_and_their_positions() {
    let f = fixture();
    let copy = open(&f);
    let page = |source: TrackSource| copy.tracks(&query(|q| q.source = source)).unwrap();

    // `Warm-up` keeps its stored order and the repeated track twice.
    let warm = page(TrackSource::Playlist(ids::WARM_UP.into()));
    assert_eq!(warm.total, 3);
    assert_eq!(ids_of(&warm), ids_at(&[0, 1, 0]));
    let positions: Vec<u32> = warm.tracks.iter().map(|t| t.position).collect();
    assert_eq!(positions, [1, 2, 3]);

    // Searching or sorting a playlist keeps each row's own position.
    let found = copy
        .tracks(&query(|q| {
            q.source = TrackSource::Playlist(ids::WARM_UP.into());
            q.search = Some("deep".into());
        }))
        .unwrap();
    assert_eq!((found.total, found.tracks[0].position), (1, 2));
    let sorted = copy
        .tracks(&query(|q| {
            q.source = TrackSource::Playlist(ids::WARM_UP.into());
            q.sort = SortKey::Title;
        }))
        .unwrap();
    assert_eq!(ids_of(&sorted), ids_at(&[1, 0, 0]));
    let positions: Vec<u32> = sorted.tracks.iter().map(|t| t.position).collect();
    assert_eq!(positions, [2, 1, 3]);

    // A folder lists every descendant playlist's tracks once each.
    let sets = page(TrackSource::Playlist(ids::SETS.into()));
    assert_eq!(sets.total, 6);
    let mut union = ids_of(&sets);
    union.sort();
    assert_eq!(union, ids_at(&[0, 1, 2, 5, 7, 10]));
    let d = direct(&f);
    let at = d.index.playlists().index_of(900_001).unwrap();
    let expected = rows_ids(
        &d,
        &d.index
            .open_view(&rbl_index::ViewSpec {
                source: rbl_index::TrackSource::PlaylistFolder(at),
                sort: rbl_index::SortColumn::TrackNo,
                descending: false,
                query: String::new(),
                filter: rbl_index::TrackFilter::default(),
            })
            .rows,
    );
    assert_eq!(ids_of(&sets), expected);

    // An empty folder is empty.
    let empty = page(TrackSource::Playlist(ids::EMPTY.into()));
    assert_eq!((empty.total, empty.tracks.len()), (0, 0));

    // A top-level playlist.
    assert_eq!(
        ids_of(&page(TrackSource::Playlist(ids::LOOSE.into()))),
        ids_at(&[3, 4])
    );
    let peak = page(TrackSource::Playlist(ids::PEAK.into()));
    assert_eq!(ids_of(&peak), ids_at(&[7, 10, 2, 5]));

    // The smart playlist `Fast`: exactly the tracks above 125 BPM.
    let fast = page(TrackSource::Playlist(ids::FAST.into()));
    let mut got = ids_of(&fast);
    got.sort();
    let mut above: Vec<String> = f
        .spec
        .tracks
        .iter()
        .filter(|t| t.bpm_x100 > 12500)
        .map(|t| t.id.clone())
        .collect();
    above.sort();
    assert_eq!(got, above);
    assert_eq!(fast.total, 7);

    // A history session's tracks in play order.
    let one = page(TrackSource::History(ids::HISTORY_ONE.into()));
    assert_eq!(ids_of(&one), ids_at(&[0, 1, 2]));
    let two = page(TrackSource::History(ids::HISTORY_TWO.into()));
    assert_eq!(ids_of(&two), ids_at(&[4, 5]));
    let positions: Vec<u32> = two.tracks.iter().map(|t| t.position).collect();
    assert_eq!(positions, [1, 2]);
}

#[test]
fn an_unknown_list_is_not_found() {
    let f = fixture();
    let copy = open(&f);
    for source in [
        TrackSource::Playlist("999999".into()),
        TrackSource::Playlist("not-a-number".into()),
        TrackSource::History("999999".into()),
        // A playlist id is not a history id, and the other way round.
        TrackSource::History(ids::WARM_UP.into()),
        TrackSource::Playlist(ids::HISTORY_ONE.into()),
    ] {
        let err = copy
            .tracks(&query(|q| q.source = source.clone()))
            .unwrap_err();
        assert!(
            matches!(err, LibraryError::UnknownPlaylist(_)),
            "{source:?}: {err}"
        );
        assert_eq!(err.info().kind, ErrorKind::NotFound);
    }
}

#[test]
fn paging_windows_the_sorted_list() {
    let f = fixture();
    let copy = open(&f);
    let sorted = |offset: usize, limit: Option<usize>| {
        copy.tracks(&query(|q| {
            q.sort = SortKey::Title;
            q.offset = offset;
            q.limit = limit;
        }))
        .unwrap()
    };
    let all = ids_of(&sorted(0, None));
    let page = sorted(3, Some(4));
    assert_eq!(page.total, 12);
    assert_eq!(ids_of(&page), all[3..7]);
    // `#` is the place in the sorted list.
    let positions: Vec<u32> = page.tracks.iter().map(|t| t.position).collect();
    assert_eq!(positions, [4, 5, 6, 7]);
    // No limit: everything from the offset.
    assert_eq!(ids_of(&sorted(9, None)), all[9..]);
    // A window that runs off the end is cut.
    assert_eq!(ids_of(&sorted(10, Some(50))), all[10..]);
    // Past the end: an empty page, the total unchanged.
    let past = sorted(40, Some(5));
    assert_eq!(past.total, 12);
    assert_eq!(past.tracks.first(), None);
    let zero = sorted(2, Some(0));
    assert_eq!(zero.total, 12);
    assert_eq!(zero.tracks.first(), None);
    // Paging applies after the search.
    let searched = copy
        .tracks(&query(|q| {
            q.search = Some("lab".into());
            q.search_field = SearchField::Label;
            q.sort = SortKey::Title;
            q.offset = 1;
            q.limit = Some(2);
        }))
        .unwrap();
    assert_eq!(searched.total, 10);
    assert_eq!(searched.tracks.len(), 2);
}

// ------------------------------------------------- playlists and histories

#[test]
fn the_playlist_tree() {
    let f = fixture();
    let copy = open(&f);
    let tree = copy.playlists(false);
    let sets = || vec!["Sets".to_string()];
    let under_sets = |name: &str| vec!["Sets".to_string(), name.to_string()];
    let node = |id: &str,
                parent: Option<&str>,
                name: &str,
                kind: PlaylistKind,
                path: Vec<String>,
                position: u32,
                count: usize| PlaylistNode {
        schema_version: LIBRARY_SCHEMA_VERSION,
        id: id.into(),
        parent_id: parent.map(Into::into),
        name: name.into(),
        kind,
        path,
        position,
        track_count: count,
        track_ids: None,
    };
    let expected = vec![
        node(ids::SETS, None, "Sets", PlaylistKind::Folder, sets(), 1, 6),
        node(
            ids::WARM_UP,
            Some(ids::SETS),
            "Warm-up",
            PlaylistKind::Playlist,
            under_sets("Warm-up"),
            1,
            3,
        ),
        node(
            ids::PEAK,
            Some(ids::SETS),
            "Peak",
            PlaylistKind::Playlist,
            under_sets("Peak"),
            2,
            4,
        ),
        node(
            ids::EMPTY,
            None,
            "Empty",
            PlaylistKind::Folder,
            vec!["Empty".into()],
            2,
            0,
        ),
        node(
            ids::LOOSE,
            None,
            "Loose",
            PlaylistKind::Playlist,
            vec!["Loose".into()],
            3,
            2,
        ),
        node(
            ids::FAST,
            None,
            "Fast",
            PlaylistKind::Smart,
            vec!["Fast".into()],
            4,
            7,
        ),
    ];
    assert_eq!(tree, expected);

    let with = copy.playlists(true);
    let members = |id: &str| {
        with.iter()
            .find(|n| n.id == id)
            .and_then(|n| n.track_ids.clone())
            .unwrap()
    };
    assert_eq!(members(ids::WARM_UP), ids_at(&[0, 1, 0]));
    assert_eq!(members(ids::PEAK), ids_at(&[7, 10, 2, 5]));
    assert_eq!(members(ids::LOOSE), ids_at(&[3, 4]));
    assert_eq!(members(ids::EMPTY), Vec::<String>::new());
    assert_eq!(members(ids::SETS).len(), 6);
    assert_eq!(members(ids::FAST).len(), 7);
    // Everything but the ids is the same.
    let stripped: Vec<PlaylistNode> = with
        .into_iter()
        .map(|mut n| {
            n.track_ids = None;
            n
        })
        .collect();
    assert_eq!(stripped, expected);
}

#[test]
fn the_history_tree() {
    let f = fixture();
    let copy = open(&f);
    let tree = copy.histories(false);
    assert_eq!(tree.len(), 3);
    let by = |id: &str| tree.iter().find(|n| n.id == id).unwrap();
    let folder = by(ids::HISTORY_FOLDER);
    assert_eq!(
        (
            folder.kind,
            folder.parent_id.clone(),
            folder.path.clone(),
            folder.position,
            folder.track_count
        ),
        (PlaylistKind::Folder, None, vec!["2026".to_string()], 1, 0)
    );
    let one = by(ids::HISTORY_ONE);
    assert_eq!(
        (
            one.kind,
            one.parent_id.as_deref(),
            one.name.as_str(),
            one.position,
            one.track_count
        ),
        (
            PlaylistKind::Playlist,
            Some(ids::HISTORY_FOLDER),
            "HISTORY 2026-09-01",
            1,
            3
        )
    );
    assert_eq!(one.path, ["2026", "HISTORY 2026-09-01"]);
    let two = by(ids::HISTORY_TWO);
    assert_eq!((two.position, two.track_count), (2, 2));
    // Depth first: the folder, then its sessions by position.
    let order: Vec<&str> = tree.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        order,
        [ids::HISTORY_FOLDER, ids::HISTORY_ONE, ids::HISTORY_TWO]
    );
    assert!(tree.iter().all(|n| n.track_ids.is_none()));

    let with = copy.histories(true);
    let members = |id: &str| {
        with.iter()
            .find(|n| n.id == id)
            .unwrap()
            .track_ids
            .clone()
            .unwrap()
    };
    assert_eq!(members(ids::HISTORY_ONE), ids_at(&[0, 1, 2]));
    assert_eq!(members(ids::HISTORY_TWO), ids_at(&[4, 5]));
    assert_eq!(members(ids::HISTORY_FOLDER), Vec::<String>::new());
}

// ---------------------------------------------------------------- details

fn color_name(id: u8) -> Option<String> {
    (id != 0).then(|| rbl_db::COLOR_NAMES[usize::from(id) - 1].to_string())
}

fn format_of(file_type: u8) -> AudioFormat {
    match file_type {
        1 => AudioFormat::Mp3,
        4 => AudioFormat::M4a,
        5 => AudioFormat::Flac,
        11 => AudioFormat::Wav,
        12 => AudioFormat::Aiff,
        other => panic!("fixture file type {other}"),
    }
}

/// The cue summary a track's cue specs add up to.
fn cues_of(t: &TrackSpec) -> CueSummary {
    let hot = |kind: u8| !matches!(kind, 0 | 4);
    let mut letters: Vec<char> = t
        .cues
        .iter()
        .filter(|c| hot(c.kind))
        .map(|c| {
            let slot = if c.kind <= 3 { c.kind - 1 } else { c.kind - 2 };
            char::from(b'A' + slot)
        })
        .collect();
    letters.sort_unstable();
    CueSummary {
        hot_cues: u8::try_from(letters.len()).unwrap(),
        hot_letters: letters.into_iter().collect(),
        memory_cues: u16::try_from(
            t.cues
                .iter()
                .filter(|c| !hot(c.kind) && c.out_msec.is_none())
                .count(),
        )
        .unwrap(),
        loops: u16::try_from(t.cues.iter().filter(|c| c.out_msec.is_some()).count()).unwrap(),
        active_loop: t.cues.iter().any(|c| c.kind == 4),
    }
}

fn playlist_ref(id: &str, name: &str, path: &[&str]) -> PlaylistRef {
    PlaylistRef {
        id: id.into(),
        name: name.into(),
        path: path.iter().map(ToString::to_string).collect(),
    }
}

/// The playlists a fixture track is in, in tree order: `Warm-up` (0, 1),
/// `Peak` (7, 10, 2, 5), `Loose` (3, 4) and the smart `Fast` (BPM above 125).
fn playlists_of(index: usize, t: &TrackSpec) -> Vec<PlaylistRef> {
    let mut out = Vec::new();
    if [0, 1].contains(&index) {
        out.push(playlist_ref(ids::WARM_UP, "Warm-up", &["Sets", "Warm-up"]));
    }
    if [7, 10, 2, 5].contains(&index) {
        out.push(playlist_ref(ids::PEAK, "Peak", &["Sets", "Peak"]));
    }
    if [3, 4].contains(&index) {
        out.push(playlist_ref(ids::LOOSE, "Loose", &["Loose"]));
    }
    if t.bpm_x100 > 12500 {
        out.push(playlist_ref(ids::FAST, "Fast", &["Fast"]));
    }
    out
}

fn expected_details(index: usize, t: &TrackSpec, map: &PathMap) -> TrackDetails {
    let text = |v: &Option<String>| v.clone();
    TrackDetails {
        summary: TrackSummary {
            schema_version: LIBRARY_SCHEMA_VERSION,
            id: t.id.clone(),
            position: u32::try_from(index).unwrap() + 1,
            title: t.title.clone(),
            artist: text(&t.artist),
            album: text(&t.album),
            genre: text(&t.genre),
            label: text(&t.label),
            key: text(&t.key),
            bpm: Some(f64::from(t.bpm_x100) / 100.0),
            bpm_x100: Some(t.bpm_x100),
            duration_sec: t.length_sec,
            rating: t.rating,
            color: t.color.and_then(color_name),
            color_id: t.color.unwrap_or(0),
            date_added: Some(t.date_added.clone()),
            file_type: Some(format_of(t.file_type)),
            file_size: t.file_size,
            file_name: t.file_name().to_string(),
            library_path: t.path.clone(),
            local_path: map.apply(&t.path),
            mapped: (!map.is_empty() && !t.path.is_empty())
                .then(|| map.map_path(&t.path).is_some()),
            analysis: AnalysisState {
                analyzed: t.analysed != 0,
                locked: t.analysed & 0x80 != 0,
                has_analysis_file: t.analysis_path.is_some(),
            },
        },
        album_artist: text(&t.album_artist),
        original_artist: text(&t.original_artist),
        composer: text(&t.composer),
        remixer: text(&t.remixer),
        lyricist: text(&t.lyricist),
        mix_name: text(&t.mix_name),
        comment: text(&t.comment),
        message: text(&t.message),
        year: t.year,
        release_date: text(&t.release_date),
        track_number: Some(t.track_no),
        disc_number: t.disc_no,
        bitrate_kbps: t.bitrate_kbps,
        sample_rate: t.sample_rate,
        bit_depth: t.bit_depth,
        play_count: t.play_count,
        date_created: text(&t.date_created),
        cues: cues_of(t),
        playlists: playlists_of(index, t),
        // The fixture's catalog has tags, but no track carries one.
        my_tags: Vec::new(),
        // The fixture stores no `ImagePath` (`NULL`); `library_artwork.rs`
        // reads one that is set.
        artwork_path: None,
    }
}

#[test]
fn every_details_field_equals_what_the_fixture_inserted() {
    let f = fixture();
    let map = PathMap::parse("/library-prefix=/local").unwrap();
    let copy = LibraryCopy::open(&f.master, &options_with_map("/library-prefix=/local")).unwrap();
    for (i, t) in f.spec.tracks.iter().enumerate() {
        let got = copy.track(&t.id).unwrap();
        assert_eq!(got, expected_details(i, t, &map), "track {i} ({})", t.id);
    }
}

#[test]
fn the_filled_details_columns_are_not_swapped_or_dropped() {
    let f = fixture();
    let copy = open(&f);
    let d = |i: usize| copy.track(&id_of(i)).unwrap();
    // Literal values, so the expectation does not share the fixture's code.
    let t2 = d(2);
    assert_eq!(t2.album_artist.as_deref(), Some("Aa Kilo"));
    assert_eq!(t2.original_artist.as_deref(), Some("Oa Lima"));
    assert_eq!(t2.composer.as_deref(), Some("Co Mike"));
    assert_eq!(t2.remixer.as_deref(), Some("Re November"));
    assert_eq!(t2.lyricist.as_deref(), Some("Ly Oscar"));
    assert_eq!(t2.mix_name.as_deref(), Some("Mix Papa"));
    assert_eq!(t2.message.as_deref(), Some("Msg Quebec"));
    assert_eq!(t2.year, Some(2004));
    assert_eq!(t2.release_date.as_deref(), Some("2004-03-04"));
    let t4 = d(4);
    assert_eq!(t4.album_artist.as_deref(), Some("Aa Romeo"));
    assert_eq!(t4.original_artist.as_deref(), Some("Oa Sierra"));
    assert_eq!(t4.composer.as_deref(), Some("Co Tango"));
    assert_eq!(t4.remixer.as_deref(), Some("Re Uniform"));
    assert_eq!(t4.lyricist.as_deref(), Some("Ly Victor"));
    assert_eq!(t4.mix_name.as_deref(), Some("Mix Whiskey"));
    assert_eq!(t4.message.as_deref(), Some("Msg Xray"));
    let t7 = d(7);
    assert_eq!(t7.composer.as_deref(), Some("Co Yankee"));
    assert_eq!(t7.lyricist.as_deref(), Some("Ly Zulu"));
    assert_eq!(t7.album_artist, None);
    assert_eq!(t7.remixer, None);
    assert_eq!(t7.mix_name, None);
    // A track that has none of them.
    let t9 = d(9);
    assert_eq!(
        (
            t9.album_artist,
            t9.original_artist,
            t9.composer,
            t9.remixer,
            t9.lyricist,
            t9.mix_name,
            t9.message
        ),
        (None, None, None, None, None, None, None)
    );
    // A track with no comment, disc number or colour.
    let t0 = d(0);
    assert_eq!(t0.summary.color, None);
    assert_eq!(t0.summary.color_id, 0);
    assert_eq!(t0.disc_number, None);
    assert_eq!(d(1).comment, None);
    assert_eq!(t0.comment.as_deref(), Some("Comment 0"));
    assert_eq!(d(1).summary.color.as_deref(), Some(rbl_db::COLOR_NAMES[0]));
    assert_eq!(d(1).summary.color_id, 1);
    assert_eq!(d(1).disc_number, Some(1));
    assert_eq!(d(11).summary.file_type, Some(AudioFormat::Wav));
    assert_eq!(d(11).summary.file_name, "windows-track.wav");
}

#[test]
fn cue_summaries_of_the_three_cued_tracks() {
    let f = fixture();
    let copy = open(&f);
    let cue = |i: usize| copy.track(&id_of(i)).unwrap().cues;
    assert_eq!(
        cue(0),
        CueSummary {
            hot_cues: 3,
            hot_letters: "ABD".into(),
            memory_cues: 1,
            loops: 0,
            active_loop: false
        }
    );
    assert_eq!(
        cue(1),
        CueSummary {
            hot_cues: 0,
            hot_letters: String::new(),
            memory_cues: 0,
            loops: 2,
            active_loop: true
        }
    );
    assert_eq!(
        cue(2),
        CueSummary {
            hot_cues: 1,
            hot_letters: "A".into(),
            memory_cues: 0,
            loops: 0,
            active_loop: false
        }
    );
    for i in 3..12 {
        assert_eq!(
            cue(i),
            CueSummary {
                hot_cues: 0,
                hot_letters: String::new(),
                memory_cues: 0,
                loops: 0,
                active_loop: false
            },
            "track {i}"
        );
    }
}

#[test]
fn analysis_states() {
    let f = fixture();
    let copy = open(&f);
    let state = |i: usize| copy.track(&id_of(i)).unwrap().summary.analysis;
    // Analysed (105), not analysed (0), locked (128: the lock bit alone).
    assert_eq!(
        state(0),
        AnalysisState {
            analyzed: true,
            locked: false,
            has_analysis_file: true
        }
    );
    assert_eq!(
        state(2),
        AnalysisState {
            analyzed: false,
            locked: false,
            has_analysis_file: false
        }
    );
    assert_eq!(
        state(3),
        AnalysisState {
            analyzed: true,
            locked: true,
            has_analysis_file: true
        }
    );
    // The list row says the same.
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    assert_eq!(page.tracks[3].analysis, state(3));
    assert_eq!(page.tracks[2].analysis, state(2));
}

#[test]
fn a_track_is_in_the_playlists_that_hold_it() {
    let f = fixture();
    let copy = open(&f);
    let names = |i: usize| -> Vec<String> {
        copy.track(&id_of(i))
            .unwrap()
            .playlists
            .into_iter()
            .map(|p| p.name)
            .collect()
    };
    // A fast warm-up track is in `Warm-up` and the smart `Fast`.
    assert_eq!(names(0), ["Warm-up", "Fast"]);
    assert_eq!(names(7), ["Peak", "Fast"]);
    assert_eq!(names(3), ["Loose"]);
    assert_eq!(names(8), Vec::<String>::new());
    let r = &copy.track(&id_of(0)).unwrap().playlists[0];
    assert_eq!(
        r,
        &playlist_ref(ids::WARM_UP, "Warm-up", &["Sets", "Warm-up"])
    );
}

#[test]
fn looking_up_many_tracks_never_stops_at_an_unknown_one() {
    let f = fixture();
    let copy = open(&f);
    let wanted: Vec<String> = ["10001", "nope", "10000", "12345", "10001"]
        .into_iter()
        .map(String::from)
        .collect();
    let out: Vec<TrackOutcome> = copy.tracks_by_id(&wanted).collect();
    assert_eq!(out.len(), 5);
    for (outcome, want) in out.iter().zip(&wanted) {
        match outcome {
            TrackOutcome::Found(d) => assert_eq!(&d.summary.id, want),
            TrackOutcome::Failed(failure) => {
                assert_eq!(&failure.id, want);
                assert_eq!(failure.schema_version, LIBRARY_SCHEMA_VERSION);
                assert_eq!(failure.error.kind, ErrorKind::NotFound);
            }
        }
    }
    let found: Vec<bool> = out
        .iter()
        .map(|o| matches!(o, TrackOutcome::Found(_)))
        .collect();
    assert_eq!(found, [true, false, true, false, true]);

    let err = copy.track("12345").unwrap_err();
    assert!(matches!(err, LibraryError::UnknownTrack(_)));
    assert_eq!(err.info().kind, ErrorKind::NotFound);
    assert!(matches!(
        copy.track("").unwrap_err(),
        LibraryError::UnknownTrack(_)
    ));
}

// ----------------------------------------------------------- path mapping

fn local_paths(opts: &LibraryOptions, f: &Fixture) -> Vec<(String, String)> {
    let copy = LibraryCopy::open(&f.master, opts).unwrap();
    copy.tracks(&TrackQuery::default())
        .unwrap()
        .tracks
        .into_iter()
        .map(|t| (t.library_path, t.local_path))
        .collect()
}

#[test]
fn path_mapping() {
    let f = fixture();
    // Without a map the local path is the library path.
    for (library, local) in local_paths(&options(), &f).iter().take(11) {
        assert_eq!(library, local);
    }

    let paths = local_paths(&options_with_map("/library-prefix=/local"), &f);
    assert_eq!(paths[0].0, "/library-prefix/music/alpha/sunrise-groove.mp3");
    assert_eq!(paths[0].1, "/local/music/alpha/sunrise-groove.mp3");
    assert_eq!(paths[2].1, "/local/music/bravo/night-shift.flac");

    // The longer pair wins.
    let paths = local_paths(
        &options_with_map("/library-prefix=/local;/library-prefix/music/alpha=/alpha-local"),
        &f,
    );
    assert_eq!(paths[0].1, "/alpha-local/sunrise-groove.mp3");
    assert_eq!(paths[1].1, "/alpha-local/deep-current.mp3");
    assert_eq!(paths[2].1, "/local/music/bravo/night-shift.flac");

    // A path no pair matches is unchanged.
    let paths = local_paths(&options_with_map("/elsewhere=/x"), &f);
    assert_eq!(paths[0].1, paths[0].0);

    // A pair matches on a folder boundary.
    let paths = local_paths(&options_with_map("/library-prefix/mus=/x"), &f);
    assert_eq!(paths[0].1, paths[0].0);

    // The Windows row maps with its own prefix.
    let paths = local_paths(&options_with_map("C:\\Music=/local/win"), &f);
    assert_eq!(paths[11].1, "/local/win/Juliet/windows-track.wav");
    assert_eq!(paths[0].1, paths[0].0);

    // Details carry the same mapping.
    let copy = LibraryCopy::open(&f.master, &options_with_map("/library-prefix=/local")).unwrap();
    let d = copy.track("10005").unwrap();
    assert_eq!(d.summary.local_path, "/local/music/echo/cold-water.wav");
}

// ------------------------------------------------------ review fixes

fn writer(f: &Fixture) -> rbl_db::Library {
    let location = rbl_db::LibraryLocation {
        master_db: f.master.clone(),
        share_root: f.dir.path().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite).unwrap()
}

#[test]
fn analysed_is_read_the_way_upstream_reads_a_number() {
    let f = fixture();
    // NULL, a REAL with the lock bit (128.5) and an unparseable text.
    writer(&f)
        .connection()
        .execute_batch(
            "UPDATE djmdContent SET Analysed = NULL WHERE ID = '10000';
             UPDATE djmdContent SET Analysed = 128.5 WHERE ID = '10001';
             UPDATE djmdContent SET Analysed = 'abc' WHERE ID = '10004';",
        )
        .unwrap();
    let copy = open(&f);
    assert_eq!(copy.unaddressable_tracks(), 0);
    let state = |i: usize| copy.track(&id_of(i)).unwrap().summary.analysis;
    assert_eq!(
        state(0),
        AnalysisState {
            analyzed: false,
            locked: false,
            has_analysis_file: true
        }
    );
    assert_eq!(
        state(1),
        AnalysisState {
            analyzed: true,
            locked: true,
            has_analysis_file: true
        }
    );
    assert_eq!(
        state(4),
        AnalysisState {
            analyzed: false,
            locked: false,
            has_analysis_file: true
        }
    );
    assert_eq!(copy.tracks(&TrackQuery::default()).unwrap().total, 12);
}

#[test]
fn a_track_with_a_non_numeric_id_is_counted() {
    let f = fixture();
    writer(&f)
        .connection()
        .execute_batch("UPDATE djmdContent SET ID = 'x-1' WHERE ID = '10011';")
        .unwrap();
    let copy = open(&f);
    assert_eq!(copy.unaddressable_tracks(), 1);
    assert_eq!(copy.info().tracks, 12);
}

#[test]
fn a_hot_journal_beside_the_source_is_recovered_on_the_copy_only() {
    let f = fixture();
    let original = open(&f).tracks(&TrackQuery::default()).unwrap();
    let w = writer(&f);
    // A transaction that outgrows a tiny cache: pages reach the file (and
    // the rollback journal is synced) before the commit.
    w.connection()
        .execute_batch(
            "PRAGMA cache_size = 10;
             BEGIN;
             UPDATE djmdContent SET Title = hex(randomblob(200000));",
        )
        .unwrap();
    let mut journal = f.master.clone().into_os_string();
    journal.push("-journal");
    let journal = PathBuf::from(journal);
    assert!(journal.is_file(), "the writer's rollback journal exists");

    // The crash image: the database as written so far and its journal.
    let source_dir = tempfile::tempdir().unwrap();
    let source = source_dir.path().join("crashed.db");
    fs::copy(&f.master, &source).unwrap();
    let mut source_journal = source.clone().into_os_string();
    source_journal.push("-journal");
    let source_journal = PathBuf::from(source_journal);
    fs::copy(&journal, &source_journal).unwrap();
    drop(w);

    let before = snapshot(source_dir.path());
    assert_eq!(before.len(), 2);
    let copy = LibraryCopy::open(&source, &options()).unwrap();
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    assert_eq!(page, original, "the copy recovered to the committed state");
    assert!(
        !copy.temp_folder().join("master.db-journal").exists(),
        "recovery consumed the copy's journal"
    );
    exercise(&copy);
    drop(copy);
    assert_eq!(
        snapshot(source_dir.path()),
        before,
        "the source is as it was"
    );
}

#[test]
fn debug_never_shows_the_passphrase() {
    let f = fixture();
    let copy = open(&f);
    let text = format!("{copy:?}");
    assert!(!text.contains(FIXTURE_PASSPHRASE), "{text}");
    assert!(text.contains("LibraryCopy"));
}

#[test]
fn info_counts_agree_with_the_tree() {
    let f = fixture();
    let copy = open(&f);
    let info = copy.info();
    let tree = copy.playlists(false);
    let kind = |k: PlaylistKind| tree.iter().filter(|n| n.kind == k).count();
    assert_eq!(info.playlists, kind(PlaylistKind::Playlist));
    assert_eq!(info.folders, kind(PlaylistKind::Folder));
    assert_eq!(info.smart_playlists, kind(PlaylistKind::Smart));
    assert_eq!(copy.playlists(false), tree);
}

#[test]
fn hot_cues_count_the_slots_hot_letters_names() {
    let f = fixture();
    let copy = open(&f);
    for i in 0..3 {
        let c = copy.track(&id_of(i)).unwrap().cues;
        assert_eq!(
            usize::from(c.hot_cues),
            c.hot_letters.chars().count(),
            "track {i}"
        );
    }
}
