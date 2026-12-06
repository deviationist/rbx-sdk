//! Fixture libraries: a real-schema, encrypted `master.db` built with
//! upstream's fixture builder, then filled by SQL through a read-write open
//! of the fixture (`is_real_install: false`, so the `RBXPORT_TEST` guard
//! lets it through).

#![allow(clippy::too_many_lines, clippy::type_complexity)] // data tables

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::fixture::{self, Shape};

/// The passphrase fixture libraries are encrypted with.
pub const FIXTURE_PASSPHRASE: &str = fixture::FIXTURE_PASSPHRASE;

/// One cue on a fixture track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueSpec {
    /// `djmdCue.Kind`: 0 memory cue or memory loop, 1 to 3 hot cue A to C,
    /// 4 the active memory loop, 5 and up hot cue D and on.
    pub kind: u8,
    pub in_msec: u32,
    /// A loop's end; `None` for a plain cue.
    pub out_msec: Option<u32>,
}

/// One fixture track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackSpec {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    /// `djmdKey.ScaleName`; `None` for a track with no key.
    pub key: Option<String>,
    pub bpm_x100: u32,
    pub length_sec: u32,
    pub rating: u8,
    /// `djmdColor.ID`, 1 to 8.
    pub color: Option<u8>,
    pub date_added: String,
    /// The tag's track number.
    pub track_no: u32,
    pub file_size: u64,
    /// `djmdContent.FileType`: 1 mp3, 4 m4a, 5 flac, 11 wav, 12 aiff.
    pub file_type: u8,
    /// The stored path (`FolderPath`); the file name is its last part.
    pub path: String,
    /// `djmdContent.Analysed`: 0 not analysed, 105 analysed, 128 locked.
    pub analysed: u32,
    pub analysis_path: Option<String>,
    pub play_count: u32,
    pub comment: Option<String>,
    /// Each of these is set on a few tracks only, with values no other field
    /// shares, so a details test can tell a swapped or dropped column.
    pub album_artist: Option<String>,
    pub original_artist: Option<String>,
    pub composer: Option<String>,
    pub remixer: Option<String>,
    pub lyricist: Option<String>,
    /// `djmdContent.Subtitle`.
    pub mix_name: Option<String>,
    /// `djmdContent.DeliveryComment`.
    pub message: Option<String>,
    pub year: Option<u16>,
    pub release_date: Option<String>,
    pub disc_no: Option<u32>,
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub bit_depth: u32,
    pub date_created: Option<String>,
    pub cues: Vec<CueSpec>,
}

impl TrackSpec {
    /// The stored file name: what follows the last `/` or `\`.
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path)
    }
}

/// What a fixture library holds. The default is the shape every library test
/// shares: 12 tracks with distinct titles; two tracks of one artist; two with
/// one BPM; keys `Am`, `8A`-style and none; analysed, not analysed and locked
/// tracks; cues on three tracks; the playlist tree `Sets` (folder) >
/// `Warm-up` (3 rows, one track repeated) and `Peak` (4 tracks), an empty
/// folder `Empty`, a top-level playlist `Loose`, the smart playlist `Fast`
/// (BPM above 125); one history folder with two sessions. The playlist and
/// history ids are the constants of this module.
#[derive(Debug, Clone, PartialEq)]
pub struct LibrarySpec {
    pub tracks: Vec<TrackSpec>,
}

/// The default library's playlist and history ids.
pub mod ids {
    pub const SETS: &str = "900001";
    pub const WARM_UP: &str = "900002";
    pub const PEAK: &str = "900003";
    pub const EMPTY: &str = "900004";
    pub const LOOSE: &str = "900005";
    pub const FAST: &str = "900006";
    pub const HISTORY_FOLDER: &str = "800000";
    pub const HISTORY_ONE: &str = "800001";
    pub const HISTORY_TWO: &str = "800002";
}

#[allow(clippy::too_many_arguments)]
fn track(
    index: u32,
    title: &str,
    artist: Option<&str>,
    album: Option<&str>,
    genre: Option<&str>,
    label: Option<&str>,
    key: Option<&str>,
    bpm_x100: u32,
    path: &str,
    file_type: u8,
    analysed: u32,
) -> TrackSpec {
    let s = |v: Option<&str>| v.map(ToString::to_string);
    TrackSpec {
        id: fixture::track_id(index as usize),
        title: title.to_string(),
        artist: s(artist),
        album: s(album),
        genre: s(genre),
        label: s(label),
        key: s(key),
        bpm_x100,
        length_sec: 240 + index * 17,
        rating: u8::try_from(index % 6).unwrap_or(0),
        color: match index % 9 {
            0 => None,
            n => u8::try_from(n).ok(),
        },
        date_added: format!("2026-{:02}-{:02}", 1 + index / 4, 3 + index * 2),
        track_no: 1 + index % 5,
        file_size: 4_000_000 + u64::from(index) * 123_457,
        file_type,
        path: path.to_string(),
        analysed,
        analysis_path: (analysed != 0)
            .then(|| format!("/PIONEER/USBANLZ/fix{index:02}/ANLZ0000.DAT")),
        play_count: index % 4,
        comment: index.is_multiple_of(3).then(|| format!("Comment {index}")),
        album_artist: None,
        original_artist: None,
        composer: None,
        remixer: None,
        lyricist: None,
        mix_name: None,
        message: None,
        year: Some(2000 + u16::try_from(index).unwrap_or(0) * 2),
        release_date: Some(format!(
            "{}-{:02}-{:02}",
            2000 + index * 2,
            1 + index % 12,
            2 + index
        )),
        disc_no: (!index.is_multiple_of(3)).then_some(index % 3),
        bitrate_kbps: 128 + index * 16,
        sample_rate: if index.is_multiple_of(2) {
            44100
        } else {
            48000
        },
        bit_depth: if index % 4 == 3 { 24 } else { 16 },
        date_created: Some(format!("2025-{:02}-{:02}", 1 + index % 12, 10 + index)),
        cues: Vec::new(),
    }
}

impl Default for LibrarySpec {
    fn default() -> Self {
        let m = "/library-prefix/music";
        let mut tracks = vec![
            track(
                0,
                "Sunrise Groove",
                Some("Alpha"),
                Some("Dawn"),
                Some("House"),
                Some("Lab One"),
                Some("Am"),
                12800,
                &format!("{m}/alpha/sunrise-groove.mp3"),
                1,
                105,
            ),
            track(
                1,
                "Deep Current",
                Some("Alpha"),
                Some("Dawn"),
                Some("House"),
                Some("Lab One"),
                Some("8A"),
                12800,
                &format!("{m}/alpha/deep-current.mp3"),
                1,
                105,
            ),
            track(
                2,
                "Night Shift",
                Some("Bravo"),
                Some("Midnight"),
                Some("Techno"),
                Some("Lab Two"),
                Some("Gm"),
                13200,
                &format!("{m}/bravo/night-shift.flac"),
                5,
                0,
            ),
            track(
                3,
                "Afterglow",
                Some("Charlie"),
                Some("Embers"),
                Some("Ambient"),
                Some("Lab Three"),
                None,
                9000,
                &format!("{m}/charlie/afterglow.aiff"),
                12,
                128,
            ),
            track(
                4,
                "Brass Parade",
                Some("Delta"),
                Some("March"),
                Some("Funk"),
                Some("Lab One"),
                Some("Dm"),
                11000,
                &format!("{m}/delta/brass-parade.mp3"),
                1,
                105,
            ),
            track(
                5,
                "Cold Water",
                Some("Echo"),
                Some("Tide"),
                Some("House"),
                Some("Lab Two"),
                Some("5B"),
                12500,
                &format!("{m}/echo/cold-water.wav"),
                11,
                105,
            ),
            track(
                6,
                "Dry Land",
                Some("Echo"),
                Some("Tide"),
                Some("Dub"),
                None,
                Some("8A"),
                12501,
                &format!("{m}/echo/dry-land.m4a"),
                4,
                0,
            ),
            track(
                7,
                "Fast Lane",
                Some("Foxtrot"),
                Some("Velocity"),
                Some("Drum & Bass"),
                Some("Lab Three"),
                Some("Em"),
                17400,
                &format!("{m}/foxtrot/fast-lane.mp3"),
                1,
                105,
            ),
            track(
                8,
                "Slow Burn",
                Some("Golf"),
                Some("Embers"),
                Some("Downtempo"),
                Some("Lab One"),
                None,
                8500,
                &format!("{m}/golf/slow-burn.flac"),
                5,
                128,
            ),
            track(
                9,
                "Mid Tempo",
                Some("Hotel"),
                None,
                Some("Pop"),
                Some("Lab Two"),
                Some("Cm"),
                12000,
                &format!("{m}/hotel/mid-tempo.mp3"),
                1,
                105,
            ),
            track(
                10,
                "Peak Hour",
                Some("India"),
                Some("Lights"),
                Some("Techno"),
                Some("Lab Three"),
                Some("Bm"),
                14000,
                &format!("{m}/india/peak-hour.aiff"),
                12,
                0,
            ),
            track(
                11,
                "Windows Track",
                Some("Juliet"),
                Some("Drive"),
                Some("Rock"),
                None,
                Some("F#m"),
                12600,
                "C:\\Music\\Juliet\\windows-track.wav",
                11,
                105,
            ),
        ];
        tracks[0].cues = vec![
            CueSpec {
                kind: 1,
                in_msec: 1000,
                out_msec: None,
            },
            CueSpec {
                kind: 2,
                in_msec: 2000,
                out_msec: None,
            },
            CueSpec {
                kind: 5,
                in_msec: 4000,
                out_msec: None,
            },
            CueSpec {
                kind: 0,
                in_msec: 500,
                out_msec: None,
            },
        ];
        tracks[1].cues = vec![
            CueSpec {
                kind: 0,
                in_msec: 8000,
                out_msec: Some(16000),
            },
            CueSpec {
                kind: 4,
                in_msec: 32000,
                out_msec: Some(48000),
            },
        ];
        tracks[2].cues = vec![CueSpec {
            kind: 1,
            in_msec: 100,
            out_msec: None,
        }];
        let set = |t: &mut TrackSpec, values: [&str; 7]| {
            let [aa, oa, co, re, ly, mix, msg] = values.map(|v| Some(v.to_string()));
            t.album_artist = aa;
            t.original_artist = oa;
            t.composer = co;
            t.remixer = re;
            t.lyricist = ly;
            t.mix_name = mix;
            t.message = msg;
        };
        set(
            &mut tracks[2],
            [
                "Aa Kilo",
                "Oa Lima",
                "Co Mike",
                "Re November",
                "Ly Oscar",
                "Mix Papa",
                "Msg Quebec",
            ],
        );
        set(
            &mut tracks[4],
            [
                "Aa Romeo",
                "Oa Sierra",
                "Co Tango",
                "Re Uniform",
                "Ly Victor",
                "Mix Whiskey",
                "Msg Xray",
            ],
        );
        // A track with some of them only.
        tracks[7].composer = Some("Co Yankee".into());
        tracks[7].lyricist = Some("Ly Zulu".into());
        Self { tracks }
    }
}

impl LibrarySpec {
    /// The default library plus five tracks whose paths are not an ordinary
    /// file under `/library-prefix`, for path-map tests. The first 12 tracks
    /// are the default's, unchanged; the five follow in this order (ids
    /// `10012` to `10016`), each with the artist `Odd`:
    ///
    /// | Title | Stored path |
    /// |---|---|
    /// | `Cloud Copy` | `/contents_1/odd/cloud.mp3` (a cloud-library path: the library resolves it under this machine's Dropbox folder when it has one) |
    /// | `No Slash` | `no-slash.mp3` (no folder at all) |
    /// | `No Path` | the empty path |
    /// | `Doubled Slash` | `/library-prefix/music//double/x.mp3` |
    /// | `Trailing Slash` | `/library-prefix/music/trailing/` |
    ///
    /// None of them is in a playlist or a history, and none is fast enough
    /// for the smart playlist `Fast`.
    #[must_use]
    pub fn odd_paths() -> Self {
        let mut spec = Self::default();
        let odd = [
            ("Cloud Copy", "/contents_1/odd/cloud.mp3", 10100),
            ("No Slash", "no-slash.mp3", 10200),
            ("No Path", "", 10300),
            (
                "Doubled Slash",
                "/library-prefix/music//double/x.mp3",
                10400,
            ),
            ("Trailing Slash", "/library-prefix/music/trailing/", 10500),
        ];
        for (index, (title, path, bpm_x100)) in (12_u32..).zip(odd) {
            let mut t = track(
                index,
                title,
                Some("Odd"),
                None,
                None,
                None,
                None,
                bpm_x100,
                path,
                1,
                0,
            );
            t.date_added = format!("2026-06-{:02}", index - 11);
            spec.tracks.push(t);
        }
        spec
    }
}

/// An SQL string literal: quoted, with `'` doubled. Fixture values only.
fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn opt(s: Option<&str>) -> String {
    s.map_or_else(|| "NULL".to_string(), lit)
}

const STAMP: &str = "'2026-01-01 00:00:00.000 +00:00'";

/// Rows for a lookup table (`djmdArtist`, ...) and the id of each name.
fn lookup(
    sql: &mut String,
    table: &str,
    column: &str,
    names: &[Option<&str>],
) -> Vec<Option<String>> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for name in names {
        let Some(name) = name else {
            out.push(None);
            continue;
        };
        let at = seen.iter().position(|s| s == name).unwrap_or_else(|| {
            seen.push(name);
            let _ = writeln!(
                sql,
                "INSERT INTO {table} (ID, {column}, rb_local_deleted, created_at, updated_at) \
                 VALUES ('{}', {}, 0, {STAMP}, {STAMP});",
                seen.len(),
                lit(name)
            );
            seen.len() - 1
        });
        out.push(Some((at + 1).to_string()));
    }
    out
}

fn spec_sql(spec: &LibrarySpec) -> String {
    let mut sql = String::from("BEGIN;\n");
    let col = |f: fn(&TrackSpec) -> Option<&str>| -> Vec<Option<&str>> {
        spec.tracks.iter().map(f).collect()
    };
    // One artist table for every role (artist, original artist, composer,
    // remixer, album artist), as rekordbox has it.
    let n = spec.tracks.len();
    let mut roles = col(|t| t.artist.as_deref());
    roles.extend(col(|t| t.original_artist.as_deref()));
    roles.extend(col(|t| t.composer.as_deref()));
    roles.extend(col(|t| t.remixer.as_deref()));
    roles.extend(col(|t| t.album_artist.as_deref()));
    let all_artists = lookup(&mut sql, "djmdArtist", "Name", &roles);
    let artists = all_artists[..n].to_vec();
    let originals = all_artists[n..2 * n].to_vec();
    let composers = all_artists[2 * n..3 * n].to_vec();
    let remixers = all_artists[3 * n..4 * n].to_vec();
    let album_artists = all_artists[4 * n..].to_vec();
    let albums = lookup(&mut sql, "djmdAlbum", "Name", &col(|t| t.album.as_deref()));
    let genres = lookup(&mut sql, "djmdGenre", "Name", &col(|t| t.genre.as_deref()));
    let labels = lookup(&mut sql, "djmdLabel", "Name", &col(|t| t.label.as_deref()));
    let keys = lookup(&mut sql, "djmdKey", "ScaleName", &col(|t| t.key.as_deref()));
    for (i, aa) in album_artists.iter().enumerate() {
        if let (Some(aa), Some(album)) = (aa, &albums[i]) {
            let _ = writeln!(
                sql,
                "UPDATE djmdAlbum SET AlbumArtistID = '{aa}' WHERE ID = '{album}';"
            );
        }
    }
    let id = |v: &Option<String>| v.as_deref().map_or_else(|| "NULL".to_string(), lit);

    let mut cue_id = 9000_u32;
    for (i, t) in spec.tracks.iter().enumerate() {
        let _ = writeln!(
            sql,
            "INSERT INTO djmdContent (ID, FolderPath, FileNameL, Title, ArtistID, AlbumID, GenreID, \
             LabelID, KeyID, BPM, Length, TrackNo, Commnt, FileType, Rating, ColorID, StockDate, \
             DJPlayCount, AnalysisDataPath, FileSize, Analysed, UUID, rb_data_status, \
             rb_local_data_status, rb_local_deleted, rb_local_synced, usn, rb_local_usn, \
             OrgArtistID, ComposerID, RemixerID, Lyricist, Subtitle, DeliveryComment, \
             ReleaseYear, ReleaseDate, DiscNo, BitRate, SampleRate, BitDepth, DateCreated, \
             created_at, updated_at) \
             VALUES ({}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, \
             {}, {}, 256, 0, 0, 0, 1000, 1000, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, \
             {STAMP}, {STAMP});",
            lit(&t.id),
            lit(&t.path),
            lit(t.file_name()),
            lit(&t.title),
            id(&artists[i]),
            id(&albums[i]),
            id(&genres[i]),
            id(&labels[i]),
            id(&keys[i]),
            t.bpm_x100,
            t.length_sec,
            t.track_no,
            opt(t.comment.as_deref()),
            t.file_type,
            t.rating,
            t.color.map_or_else(|| "NULL".to_string(), |c| lit(&c.to_string())),
            lit(&t.date_added),
            t.play_count,
            opt(t.analysis_path.as_deref()),
            t.file_size,
            t.analysed,
            lit(&format!("fixture-content-{i:08}-0000-4000-8000-000000000000")),
            id(&originals[i]),
            id(&composers[i]),
            id(&remixers[i]),
            opt(t.lyricist.as_deref()),
            opt(t.mix_name.as_deref()),
            opt(t.message.as_deref()),
            t.year.map_or_else(|| "NULL".to_string(), |v| v.to_string()),
            opt(t.release_date.as_deref()),
            t.disc_no.map_or_else(|| "NULL".to_string(), |v| v.to_string()),
            t.bitrate_kbps,
            t.sample_rate,
            t.bit_depth,
            opt(t.date_created.as_deref()),
        );
        for cue in &t.cues {
            cue_id += 1;
            let _ = writeln!(
                sql,
                "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, ColorTableIndex, \
                 ActiveLoop, Comment, BeatLoopSize, rb_local_deleted, created_at, updated_at) \
                 VALUES ('{cue_id}', {}, {}, {}, {}, -1, 0, {}, '', 0, 0, {STAMP}, {STAMP});",
                lit(&t.id),
                cue.in_msec,
                cue.out_msec.map_or(-1, i64::from),
                cue.kind,
                u8::from(cue.kind == 4),
            );
        }
    }

    // The playlist tree. `Attribute`: 0 playlist, 1 folder, 4 intelligent.
    let smart = format!(
        "<NODE Id=\"{}\" LogicalOperator=\"1\" AutomaticUpdate=\"0\">\
         <CONDITION PropertyName=\"bpm\" Operator=\"3\" ValueUnit=\"0\" ValueLeft=\"12500\" \
         ValueRight=\"0\"/></NODE>",
        ids::FAST
    );
    let playlists: [(&str, u32, &str, u8, &str, Option<&str>); 6] = [
        (ids::SETS, 1, "Sets", 1, "root", None),
        (ids::WARM_UP, 1, "Warm-up", 0, ids::SETS, None),
        (ids::PEAK, 2, "Peak", 0, ids::SETS, None),
        (ids::EMPTY, 2, "Empty", 1, "root", None),
        (ids::LOOSE, 3, "Loose", 0, "root", None),
        (ids::FAST, 4, "Fast", 4, "root", Some(&smart)),
    ];
    for (pid, seq, name, attribute, parent, rule) in playlists {
        let _ = writeln!(
            sql,
            "INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, SmartList, UUID, \
             rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, \
             rb_local_usn, created_at, updated_at) VALUES ('{pid}', {seq}, {}, {attribute}, \
             '{parent}', {}, {}, 256, 0, 0, 0, 1000, 1000, {STAMP}, {STAMP});",
            lit(name),
            opt(rule),
            lit(&format!("fixture-playlist-{pid}")),
        );
    }
    // Members by track index, in list order. `Warm-up` repeats track 0.
    let members: [(&str, &[usize]); 3] = [
        (ids::WARM_UP, &[0, 1, 0]),
        (ids::PEAK, &[7, 10, 2, 5]),
        (ids::LOOSE, &[3, 4]),
    ];
    for (pid, rows) in members {
        for (n, track_index) in rows.iter().enumerate() {
            let _ = writeln!(
                sql,
                "INSERT INTO djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, UUID, \
                 rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, \
                 usn, rb_local_usn, created_at, updated_at) VALUES ('fixture-song-{pid}-{n}', \
                 '{pid}', {}, {}, 'fixture-spuuid-{pid}-{n}', 256, 0, 0, 0, 1000, 1000, {STAMP}, {STAMP});",
                lit(&fixture::track_id(*track_index)),
                n + 1,
            );
        }
    }

    // One history folder with two sessions. `Attribute`: 1 folder, 0 session.
    let histories: [(&str, u32, &str, u8, &str); 3] = [
        (ids::HISTORY_FOLDER, 1, "2026", 1, "root"),
        (
            ids::HISTORY_ONE,
            1,
            "HISTORY 2026-09-01",
            0,
            ids::HISTORY_FOLDER,
        ),
        (
            ids::HISTORY_TWO,
            2,
            "HISTORY 2026-09-02",
            0,
            ids::HISTORY_FOLDER,
        ),
    ];
    for (hid, seq, name, attribute, parent) in histories {
        let _ = writeln!(
            sql,
            "INSERT INTO djmdHistory (ID, Seq, Name, Attribute, ParentID, DateCreated, UUID, \
             rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, \
             rb_local_usn, created_at, updated_at) VALUES ('{hid}', {seq}, {}, {attribute}, \
             '{parent}', '2026-09-0{seq} 20:00:00', {}, 0, 0, 0, 0, NULL, 1000, {STAMP}, {STAMP});",
            lit(name),
            lit(&format!("fixture-history-{hid}")),
        );
    }
    let sessions: [(&str, &[usize]); 2] =
        [(ids::HISTORY_ONE, &[0, 1, 2]), (ids::HISTORY_TWO, &[4, 5])];
    for (hid, rows) in sessions {
        for (n, track_index) in rows.iter().enumerate() {
            let _ = writeln!(
                sql,
                "INSERT INTO djmdSongHistory (ID, HistoryID, ContentID, TrackNo, UUID, \
                 rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, \
                 usn, rb_local_usn, created_at, updated_at) VALUES ('fixture-play-{hid}-{n}', \
                 '{hid}', {}, {}, 'fixture-shuuid-{hid}-{n}', 0, 0, 0, 0, NULL, 1000, {STAMP}, {STAMP});",
                lit(&fixture::track_id(*track_index)),
                n + 1,
            );
        }
    }
    sql.push_str("COMMIT;\n");
    sql
}

fn io_error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// Builds an encrypted fixture library in `dir` and returns the path of its
/// `master.db`. The passphrase is [`FIXTURE_PASSPHRASE`].
pub fn fixture_library(dir: &Path, spec: &LibrarySpec) -> io::Result<PathBuf> {
    let location = fixture::build(
        dir,
        Shape {
            tracks: 0,
            playlists: 0,
            tracks_per_playlist: 0,
            history_sessions: 0,
            start_usn: 1000,
        },
    )
    .map_err(io_error)?;
    fixture_sql(&location.master_db, &spec_sql(spec))?;
    Ok(location.master_db)
}

/// Runs `sql` on the fixture library at `master_db` through a read-write open
/// of the fixture, for tests that must damage or reshape one: a NULL in a
/// NOT NULL column, a dropped schema row. Test support only.
///
/// What keeps it off a real library, checked before anything is opened:
/// - a library in use is refused: its folder holds a `-wal`, `-shm` or
///   `-journal` file or rekordbox's working files (the listing of
///   [`crate::library_in_use`]), or cannot be listed. SQLite replays a hot
///   journal when it first locks a file, before any page is decrypted, so
///   this check comes before the open;
/// - the installed library is refused, as every library read refuses it;
/// - the open uses [`FIXTURE_PASSPHRASE`], so a library with another key
///   fails at its first page read.
///
/// Upstream's own guard (`RBXPORT_TEST`) does not apply here: it guards only
/// opens with `is_real_install`, and this open is not one.
pub fn fixture_sql(master_db: &Path, sql: &str) -> io::Result<()> {
    let in_use = crate::library_in_use(master_db).map_err(io_error)?;
    if in_use.in_use {
        return Err(io_error(format!(
            "{} is in use ({}): fixture_sql refuses it",
            master_db.display(),
            in_use.files.join(", ")
        )));
    }
    let installed = crate::library::detect_installed().map_err(io_error)?;
    crate::library::refuse_installed(master_db, &installed).map_err(io_error)?;
    let folder = master_db
        .parent()
        .ok_or_else(|| io_error("the fixture's master.db has no folder"))?;
    let location = rbl_db::LibraryLocation {
        master_db: master_db.to_path_buf(),
        share_root: folder.join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let library = rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite).map_err(io_error)?;
    library.connection().execute_batch(sql).map_err(io_error)?;
    Ok(())
}

/// Writes the `options.json` rekordbox's agent would keep for the fixture at
/// `master_db`, into `dir`, and returns its path: what `RBXPORT_OPTIONS`
/// points `rbl_db::detect()` at, so a test can make a fixture look like the
/// installed library.
pub fn installed_options_json(dir: &Path, master_db: &Path) -> io::Result<PathBuf> {
    let to = dir.join("options.json");
    fixture::write_options_json(&to, &master_db.to_string_lossy(), FIXTURE_PASSPHRASE)
        .map_err(io_error)?;
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_spec_has_the_promised_shape() {
        let spec = LibrarySpec::default();
        assert_eq!(spec.tracks.len(), 12);
        let titles: std::collections::BTreeSet<_> = spec.tracks.iter().map(|t| &t.title).collect();
        assert_eq!(titles.len(), 12, "titles are distinct");
        let alpha = spec
            .tracks
            .iter()
            .filter(|t| t.artist.as_deref() == Some("Alpha"))
            .count();
        assert_eq!(alpha, 2, "two tracks share one artist");
        let mut bpms: Vec<_> = spec.tracks.iter().map(|t| t.bpm_x100).collect();
        bpms.sort_unstable();
        bpms.dedup();
        assert_eq!(bpms.len(), 11, "exactly two tracks share a BPM");
        assert!(spec.tracks.iter().any(|t| t.key.is_none()));
        assert!(spec.tracks.iter().any(|t| t.key.as_deref() == Some("Am")));
        assert!(spec.tracks.iter().any(|t| t.key.as_deref() == Some("8A")));
        assert!(spec.tracks.iter().any(|t| t.analysed == 0));
        assert!(spec.tracks.iter().any(|t| t.analysed == 105));
        assert!(spec.tracks.iter().any(|t| t.analysed == 128));
        assert_eq!(spec.tracks.iter().filter(|t| !t.cues.is_empty()).count(), 3);
        let kinds: Vec<u8> = spec
            .tracks
            .iter()
            .flat_map(|t| t.cues.iter().map(|c| c.kind))
            .collect();
        for k in [0, 1, 2, 4, 5] {
            assert!(kinds.contains(&k), "cue kind {k}");
        }
        assert!(spec
            .tracks
            .iter()
            .any(|t| t.path.starts_with("C:\\Music\\")));
        assert_eq!(spec.tracks[11].file_name(), "windows-track.wav");
        let types: std::collections::BTreeSet<_> =
            spec.tracks.iter().map(|t| t.file_type).collect();
        assert_eq!(types.into_iter().collect::<Vec<_>>(), [1, 4, 5, 11, 12]);
    }

    #[test]
    fn odd_paths_is_the_default_plus_five_rows() {
        let default = LibrarySpec::default();
        let spec = LibrarySpec::odd_paths();
        assert_eq!(spec.tracks.len(), 17);
        assert_eq!(spec.tracks[..12], default.tracks[..]);
        let odd: Vec<(&str, &str, &str, &str)> = spec.tracks[12..]
            .iter()
            .map(|t| {
                (
                    t.id.as_str(),
                    t.title.as_str(),
                    t.path.as_str(),
                    t.file_name(),
                )
            })
            .collect();
        assert_eq!(
            odd,
            [
                (
                    "10012",
                    "Cloud Copy",
                    "/contents_1/odd/cloud.mp3",
                    "cloud.mp3"
                ),
                ("10013", "No Slash", "no-slash.mp3", "no-slash.mp3"),
                ("10014", "No Path", "", ""),
                (
                    "10015",
                    "Doubled Slash",
                    "/library-prefix/music//double/x.mp3",
                    "x.mp3"
                ),
                (
                    "10016",
                    "Trailing Slash",
                    "/library-prefix/music/trailing/",
                    ""
                ),
            ]
        );
        let ids: std::collections::BTreeSet<_> = spec.tracks.iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), 17, "ids are distinct");
        let titles: std::collections::BTreeSet<_> = spec.tracks.iter().map(|t| &t.title).collect();
        assert_eq!(titles.len(), 17, "titles are distinct");
        // Out of the smart playlist `Fast` (BPM above 125).
        assert!(spec.tracks[12..].iter().all(|t| t.bpm_x100 <= 12500));
    }

    /// The odd rows survive the round through a real library: it builds,
    /// opens and lists all 17, each with the path the library resolves.
    #[test]
    fn the_odd_paths_library_opens_and_lists_every_row() {
        use crate::library::{LibraryCopy, LibraryOptions, TrackQuery};

        let dir = tempfile::tempdir().unwrap();
        let spec = LibrarySpec::odd_paths();
        let master = fixture_library(dir.path(), &spec).unwrap();
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        let copy = LibraryCopy::open(&master, &options).unwrap();
        assert_eq!(copy.info().tracks, 17);
        assert_eq!(copy.unaddressable_tracks(), 0);
        let page = copy.tracks(&TrackQuery::default()).unwrap();
        assert_eq!(page.total, 17);
        let listed: Vec<(&str, &str)> = page
            .tracks
            .iter()
            .map(|t| (t.id.as_str(), t.library_path.as_str()))
            .collect();
        for (t, (id, library_path)) in spec.tracks.iter().zip(&listed) {
            assert_eq!(*id, t.id);
            if t.title == "Cloud Copy" {
                // Resolved on this machine: as stored, or under its Dropbox
                // folder when it has one.
                assert!(
                    library_path.ends_with("/contents_1/odd/cloud.mp3"),
                    "{library_path}"
                );
            } else {
                assert_eq!(*library_path, t.path, "{}", t.title);
            }
        }
        // Without a map the local path is the library path (backslashes read
        // as `/`), odd or not, and nothing says `mapped`.
        for t in &page.tracks {
            assert_eq!(t.local_path, t.library_path.replace('\\', "/"));
            assert_eq!(t.mapped, None);
        }
        // Each row's details can be read by id, the pathless one included.
        for t in &spec.tracks {
            let details = copy.track(&t.id).unwrap();
            assert_eq!(details.summary.title, t.title);
            assert_eq!(details.summary.file_name, t.file_name());
        }
        // The default library's playlists are untouched by the extra rows.
        assert_eq!(copy.info().playlists, 3);
    }

    #[test]
    fn the_sql_escapes_quotes() {
        assert_eq!(lit("it's"), "'it''s'");
        assert_eq!(opt(None), "NULL");
    }
}
