//! `summarize_analysis`: a track's analysis files, parsed back through
//! upstream's reader. Read-only: each file is read as bytes, nothing is
//! opened for writing.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::model::{AnalysisFileSummary, AnalysisFilesSummary};
use crate::error::LibraryError;
use crate::library::open::guard;
use crate::version::EDIT_SCHEMA_VERSION;

/// The waveform sections whose entries are counted.
const WAVEFORMS: [&[u8; 4]; 7] = [
    b"PWAV", b"PWV2", b"PWV3", b"PWV4", b"PWV5", b"PWV6", b"PWV7",
];

/// A share-relative analysis path as a path under `share`: `/`-separated
/// names only. A `..`, a `.`, a drive or a root inside it is refused
/// (`InvalidOptions`), so a stored value cannot lead outside the share.
pub(crate) fn under_share(share: &Path, analysis_data_path: &str) -> Result<PathBuf, LibraryError> {
    let relative = analysis_data_path.trim_start_matches('/');
    let bad = || {
        LibraryError::InvalidOptions(format!(
            "analysis path `{analysis_data_path}` is not a plain share-relative path"
        ))
    };
    if relative.is_empty() || relative.contains('\\') {
        return Err(bad());
    }
    let path = Path::new(relative);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(bad());
    }
    if relative
        .split('/')
        .any(|name| name.is_empty() || name == "." || name == "..")
    {
        return Err(bad());
    }
    Ok(share.join(path))
}

/// The file beside `dat` with another extension, and its share-relative
/// path beside `relative`.
fn sibling(dat: &Path, relative: &str, extension: &str) -> (PathBuf, String) {
    let stem = relative.rsplit_once('.').map_or(relative, |(stem, _)| stem);
    (
        rbl_anlz::sibling(dat, extension),
        format!("{stem}.{extension}"),
    )
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, LibraryError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(LibraryError::Io(e)),
    }
}

/// Parses an analysis file's bytes, a panic upstream included, as `Unreadable`.
pub(crate) fn parse(bytes: &[u8], what: &str) -> Result<rbl_anlz::Anlz, LibraryError> {
    guard("parsing an analysis file", || rbl_anlz::parse(bytes))?
        .map_err(|e| LibraryError::Unreadable(format!("{what} does not parse: {e}")))
}

/// A section tag as text.
fn tag_text(section: &rbl_anlz::Section) -> String {
    String::from_utf8_lossy(&section.tag.0).into_owned()
}

/// Reads a track's analysis files back: for each of `.DAT`, `.EXT` and
/// `.2EX` beside `analysis_data_path` (share-relative, as the library stores
/// it), whether it is there, its size, its sections in order and what
/// `PPTH` names; the `.DAT`'s grid (beat count, first beat, its tempo); the
/// entries of each waveform section; and whether rekordbox's `.3EX` is
/// beside them.
///
/// A file that is not there is reported as absent. A file that does not
/// parse is `Unreadable`; an analysis path with `..`, `.`, a backslash or
/// nothing in it is `InvalidOptions`. Read-only: each file is read as bytes.
pub fn summarize_analysis(
    share: &Path,
    analysis_data_path: &str,
) -> Result<AnalysisFilesSummary, LibraryError> {
    let dat = under_share(share, analysis_data_path)?;
    let relative = format!("/{}", analysis_data_path.trim_start_matches('/'));
    let mut files = Vec::with_capacity(3);
    let mut parsed: Vec<rbl_anlz::Anlz> = Vec::with_capacity(3);
    for extension in ["DAT", "EXT", "2EX"] {
        let (path, shown) = if extension == "DAT" {
            (dat.clone(), relative.clone())
        } else {
            sibling(&dat, &relative, extension)
        };
        let Some(bytes) = read_optional(&path)? else {
            files.push(AnalysisFileSummary {
                extension: extension.to_string(),
                path: shown,
                present: false,
                size: None,
                sections: Vec::new(),
                ppth: None,
            });
            continue;
        };
        let anlz = parse(&bytes, &shown)?;
        files.push(AnalysisFileSummary {
            extension: extension.to_string(),
            path: shown,
            present: true,
            size: Some(bytes.len() as u64),
            sections: anlz.sections.iter().map(tag_text).collect(),
            ppth: anlz.path(),
        });
        parsed.push(anlz);
    }
    let grid = files
        .first()
        .filter(|f| f.present)
        .and_then(|_| parsed.first())
        .and_then(rbl_anlz::Anlz::beat_grid);
    let mut waveforms = BTreeMap::new();
    for anlz in &parsed {
        for tag in WAVEFORMS {
            let name = String::from_utf8_lossy(tag).into_owned();
            if waveforms.contains_key(&name) {
                continue;
            }
            if let Some((stride, payload)) = anlz.waveform(tag) {
                waveforms.insert(name, payload.len() as u64 / u64::from(stride.max(1)));
            }
        }
    }
    let (three_ex, _) = sibling(&dat, &relative, "3EX");
    let has_3ex = std::fs::symlink_metadata(&three_ex).is_ok();
    Ok(AnalysisFilesSummary {
        schema_version: EDIT_SCHEMA_VERSION,
        analysis_path: analysis_data_path.to_string(),
        files,
        beats: grid
            .as_ref()
            .map(|g| u32::try_from(g.len()).unwrap_or(u32::MAX)),
        first_beat_ms: grid.as_ref().and_then(|g| g.first()).map(|b| b.time_ms),
        grid_bpm_x100: grid
            .as_ref()
            .and_then(|g| g.first())
            .map(|b| u32::from(b.tempo_x100)),
        waveforms,
        has_3ex,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_share_relative_paths_are_taken() {
        let share = Path::new("/s");
        assert_eq!(
            under_share(share, "/PIONEER/USBANLZ/abc/def/ANLZ0000.DAT").unwrap(),
            Path::new("/s/PIONEER/USBANLZ/abc/def/ANLZ0000.DAT")
        );
        for bad in [
            "",
            "/",
            "/PIONEER/../../x",
            "/PIONEER/./x",
            "/PIONEER//x",
            "PIONEER\\x",
            "/a/..",
        ] {
            assert!(
                matches!(
                    under_share(share, bad),
                    Err(LibraryError::InvalidOptions(_))
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_missing_folder_reports_three_absent_files() {
        let share = tempfile::tempdir().unwrap();
        let s = summarize_analysis(share.path(), "/PIONEER/USBANLZ/abc/def/ANLZ0000.DAT").unwrap();
        assert_eq!(s.files.len(), 3);
        assert!(s.files.iter().all(|f| !f.present));
        assert_eq!(
            s.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            [
                "/PIONEER/USBANLZ/abc/def/ANLZ0000.DAT",
                "/PIONEER/USBANLZ/abc/def/ANLZ0000.EXT",
                "/PIONEER/USBANLZ/abc/def/ANLZ0000.2EX",
            ]
        );
        assert_eq!((s.beats, s.has_3ex), (None, false));
        assert!(s.waveforms.is_empty());
    }

    #[test]
    fn authored_files_read_back_in_rekordboxs_order() {
        let share = tempfile::tempdir().unwrap();
        let relative = "/PIONEER/USBANLZ/abc/def/ANLZ0000.DAT";
        let dat = under_share(share.path(), relative).unwrap();
        std::fs::create_dir_all(dat.parent().unwrap()).unwrap();
        let beats: Vec<rbl_anlz::Beat> = (0..8_u16)
            .map(|i| rbl_anlz::Beat {
                beat_number: i % 4 + 1,
                tempo_x100: 12000,
                time_ms: 100 + u32::from(i) * 500,
            })
            .collect();
        let waves = rbl_anlz::RekordboxWaves {
            pwav: vec![1; 400],
            pwv2: vec![2; 100],
            pwvc: [300, 300, 500],
            pwv3: vec![3; 150],
            pwv4: vec![4; 1200 * 6],
            pwv5: vec![5; 300],
            pwv6: vec![6; 1200 * 3],
            pwv7: vec![7; 450],
        };
        let files = rbl_anlz::author_with_rekordbox_waves(
            &rbl_anlz::share_tree_ppth("/music/a.wav"),
            &beats,
            &waves,
            rbl_anlz::Existing::default(),
        );
        std::fs::write(&dat, &files.dat).unwrap();
        std::fs::write(rbl_anlz::sibling(&dat, "EXT"), &files.ext).unwrap();
        std::fs::write(rbl_anlz::sibling(&dat, "2EX"), &files.two_ex).unwrap();
        let s = summarize_analysis(share.path(), relative).unwrap();
        let sections: Vec<Vec<&str>> = s
            .files
            .iter()
            .map(|f| f.sections.iter().map(String::as_str).collect())
            .collect();
        assert_eq!(
            sections,
            [
                vec!["PPTH", "PVBR", "PQTZ", "PWAV", "PWV2", "PCOB", "PCOB"],
                vec!["PPTH", "PWV3", "PCOB", "PCOB", "PCO2", "PCO2", "PWV5", "PWV4"],
                vec!["PPTH", "PWV7", "PWV6", "PWVC"],
            ]
        );
        assert!(s.files.iter().all(|f| f.ppth.as_deref() == Some("?/a.wav")));
        assert_eq!(s.files[0].size, Some(files.dat.len() as u64));
        assert_eq!(
            (s.beats, s.first_beat_ms, s.grid_bpm_x100),
            (Some(8), Some(100), Some(12000))
        );
        assert_eq!(s.waveforms["PWAV"], 400);
        assert_eq!(s.waveforms["PWV2"], 100);
        assert_eq!(s.waveforms["PWV3"], 150);
        assert_eq!(s.waveforms["PWV4"], 1200);
        assert_eq!(s.waveforms["PWV5"], 150);
        assert_eq!(s.waveforms["PWV6"], 1200);
        assert_eq!(s.waveforms["PWV7"], 150);
        assert!(!s.has_3ex);
        std::fs::write(rbl_anlz::sibling(&dat, "3EX"), b"x").unwrap();
        assert!(summarize_analysis(share.path(), relative).unwrap().has_3ex);
        // A file that does not parse.
        std::fs::write(rbl_anlz::sibling(&dat, "EXT"), b"junk").unwrap();
        assert!(matches!(
            summarize_analysis(share.path(), relative),
            Err(LibraryError::Unreadable(_))
        ));
    }
}
