//! The share check (`share_check`), the share guard of the writes into a
//! copy's share folder, as a read: the share folder, the folders upstream
//! writes under, and the three-character folders of `PIONEER/Artwork` and
//! `PIONEER/USBANLZ`, in any letter case. Each case in its own temp folder; the share check
//! opens no database, so the `master.db` here is an empty file. Needs the
//! feature `rekordbox`.
//!
//! Elsewhere: the add's refusals through the same guard, and the upstream
//! pin that shows why it looks at the three-character folders, are in
//! `tests/edit_add.rs`.
#![cfg(all(feature = "rekordbox", unix))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use rbx_sdk::{share_check, ShareProblem, ShareReason};

/// `<root>/library/master.db` (empty) with
/// `<root>/library/share/PIONEER/{USBANLZ,Artwork}`, and an empty folder
/// `<root>/outside` for links to point at.
struct Copy {
    root: tempfile::TempDir,
    master: PathBuf,
    share: PathBuf,
}

impl Copy {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("library");
        let share = folder.join("share");
        fs::create_dir_all(share.join("PIONEER/USBANLZ")).unwrap();
        fs::create_dir_all(share.join("PIONEER/Artwork")).unwrap();
        let master = folder.join("master.db");
        fs::write(&master, b"").unwrap();
        fs::create_dir(root.path().join("outside")).unwrap();
        Copy {
            root,
            master,
            share,
        }
    }

    fn artwork(&self) -> PathBuf {
        self.share.join("PIONEER/Artwork")
    }

    fn outside(&self) -> PathBuf {
        self.root.path().join("outside")
    }

    /// Every entry under the root, with its type and (for a file) bytes:
    /// what a read must leave as it was.
    fn state(&self) -> BTreeMap<PathBuf, String> {
        let mut out = BTreeMap::new();
        let mut stack = vec![self.root.path().to_path_buf()];
        while let Some(at) = stack.pop() {
            for entry in fs::read_dir(&at).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                let what = if meta.file_type().is_symlink() {
                    format!("link {}", fs::read_link(&path).unwrap().display())
                } else if meta.is_dir() {
                    stack.push(path.clone());
                    "folder".to_string()
                } else {
                    format!("file {:?}", fs::read(&path).unwrap())
                };
                out.insert(path, what);
            }
        }
        out
    }

    fn unsafe_(&self) -> ShareProblem {
        let before = self.state();
        let problem = share_check(&self.master).unwrap_err();
        assert_eq!(self.state(), before, "the check changed nothing");
        assert_eq!(problem.reason, ShareReason::TargetUnsafe, "{problem}");
        problem
    }
}

#[test]
fn a_plain_share_is_given_back() {
    let copy = Copy::new();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
    // Plain three-character folders, with an image filed in one, and
    // anything under another name.
    for name in ["3f2", "ABC", "000"] {
        fs::create_dir(copy.artwork().join(name)).unwrap();
    }
    fs::create_dir_all(
        copy.artwork()
            .join("3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21"),
    )
    .unwrap();
    fs::write(
        copy.artwork()
            .join("3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.png"),
        b"png",
    )
    .unwrap();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
    // The database itself is not looked at: it need not be there.
    fs::remove_file(&copy.master).unwrap();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
}

/// Where `PIONEER`, `Artwork` or `USBANLZ` is not there, the write makes
/// it under the share: nothing to refuse.
#[test]
fn folders_not_there_are_made_later() {
    let copy = Copy::new();
    fs::remove_dir(copy.artwork()).unwrap();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
    fs::remove_dir_all(copy.share.join("PIONEER")).unwrap();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
}

#[test]
fn a_share_that_is_not_a_folder_is_missing() {
    let copy = Copy::new();
    let aside = copy.root.path().join("share-aside");
    fs::rename(&copy.share, &aside).unwrap();
    let check = |what: &str| {
        let problem = share_check(&copy.master).unwrap_err();
        assert_eq!(problem.reason, ShareReason::ShareMissing, "{what}");
        assert_eq!(
            problem.message,
            format!(
                "{} is not a folder: make the library's share folder first",
                copy.share.display()
            ),
            "{what}"
        );
    };
    check("not there");
    fs::write(&copy.share, b"").unwrap();
    check("a file");
    fs::remove_file(&copy.share).unwrap();
    symlink(&aside, &copy.share).unwrap();
    check("a link to a folder");
}

/// `PIONEER`, `PIONEER/Artwork` or `PIONEER/USBANLZ` as a link or a file.
#[test]
fn a_linked_or_filed_upper_folder_is_unsafe() {
    for name in ["PIONEER", "PIONEER/Artwork", "PIONEER/USBANLZ"] {
        for link in [true, false] {
            let copy = Copy::new();
            let at = copy.share.join(name);
            fs::remove_dir_all(&at).unwrap();
            if link {
                symlink(copy.outside(), &at).unwrap();
            } else {
                fs::write(&at, b"a file").unwrap();
            }
            let problem = copy.unsafe_();
            assert_eq!(
                problem.message,
                format!(
                    "{} is not a plain folder (a link or a file): nothing is written through it",
                    at.display()
                ),
                "{name} {link}"
            );
            assert_eq!(fs::read_dir(copy.outside()).unwrap().count(), 0);
        }
    }
}

/// The two folders upstream names the first level of by a UUID's first
/// three characters, and what the message says it files there.
const BUCKETED: [(&str, &str); 2] = [
    ("PIONEER/Artwork", "artwork"),
    ("PIONEER/USBANLZ", "analysis files"),
];

/// Every entry of `Artwork` or `USBANLZ` named as upstream could name its
/// first level must be a plain folder: a link (to a folder, to a file, or
/// dangling) or a file is refused, in any letter case, and with code points
/// HFS+ ignores in the name.
#[test]
fn a_three_character_entry_that_is_not_a_plain_folder_is_unsafe() {
    let cases: [(&str, &str); 7] = [
        ("3f2", "link to a folder"),
        ("ABC", "upper-case link"),
        ("aBc", "mixed-case link"),
        ("0a1", "file"),
        ("fff", "dangling link"),
        ("e0e", "link to a file"),
        ("a\u{200c}bc", "link with a code point HFS+ ignores"),
    ];
    for ((folder, files), (name, what)) in BUCKETED
        .iter()
        .flat_map(|b| cases.iter().map(move |c| (*b, *c)))
    {
        let copy = Copy::new();
        let at = copy.share.join(folder).join(name);
        match what {
            "file" => fs::write(&at, b"not a folder").unwrap(),
            "dangling link" => symlink(copy.root.path().join("nowhere"), &at).unwrap(),
            "link to a file" => {
                let file = copy.root.path().join("a-file");
                fs::write(&file, b"").unwrap();
                symlink(&file, &at).unwrap();
            }
            _ => symlink(copy.outside(), &at).unwrap(),
        }
        let problem = copy.unsafe_();
        assert_eq!(
            problem.message,
            format!(
                "{} is not a plain folder (a link or a file): upstream files {files} in a \
                 folder of that name, and nothing is written through it",
                at.display()
            ),
            "{folder}: {what}"
        );
        assert_eq!(fs::read_dir(copy.outside()).unwrap().count(), 0, "{what}");
    }
}

/// Several: the first in name order is named, with how many more.
#[test]
fn the_first_is_named_and_the_rest_counted() {
    let copy = Copy::new();
    // `abd` and `ABC`, not `abc`: a case-insensitive file system (APFS)
    // holds one of `abc` and `ABC` only.
    for name in ["fff", "abd", "ABC"] {
        symlink(copy.outside(), copy.artwork().join(name)).unwrap();
    }
    let problem = copy.unsafe_();
    assert!(
        problem.message.starts_with(&format!(
            "{} (and 2 more) is not a plain folder",
            copy.artwork().join("ABC").display()
        )),
        "{problem}"
    );
    fs::remove_file(copy.artwork().join("fff")).unwrap();
    fs::remove_file(copy.artwork().join("ABC")).unwrap();
    let problem = copy.unsafe_();
    assert!(
        problem.message.starts_with(&format!(
            "{} is not a plain folder",
            copy.artwork().join("abd").display()
        )),
        "{problem}"
    );
}

/// Names upstream never picks are not looked at, whatever they are, in
/// either folder: among them an exported library's `P001` (its analysis
/// layout, `USBANLZ/P001/0001/`) and a zero-width space HFS+ keeps.
#[test]
fn other_names_are_not_looked_at() {
    let copy = Copy::new();
    for (folder, _) in BUCKETED {
        for name in [
            "misc",
            "abcd",
            "ab",
            "abg",
            ".DS_Store",
            "3f2.jpg",
            "P001",
            "\u{200b}abc",
        ] {
            symlink(copy.outside(), copy.share.join(folder).join(name)).unwrap();
        }
    }
    fs::write(copy.artwork().join("keep.jpg"), b"art").unwrap();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
}

/// rekordbox's own layout passes: analysis files in
/// `USBANLZ/<b>/<rest of the UUID>/`, artwork in `Artwork/<b>/<uuid>/`.
#[test]
fn rekordbox_layout_passes() {
    let copy = Copy::new();
    let uuid = "3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21";
    let anlz = copy.share.join("PIONEER/USBANLZ/3f2").join(&uuid[3..]);
    fs::create_dir_all(&anlz).unwrap();
    for name in ["ANLZ0000.DAT", "ANLZ0000.EXT", "ANLZ0000.2EX"] {
        fs::write(anlz.join(name), b"PMAI").unwrap();
    }
    let art = copy.artwork().join("3f2").join(uuid);
    fs::create_dir_all(&art).unwrap();
    fs::write(art.join("artwork.jpg"), b"jpg").unwrap();
    assert_eq!(share_check(&copy.master).unwrap(), copy.share);
}

/// An `Artwork` or `USBANLZ` folder that cannot be listed is refused: what
/// it holds is not known. Root lists any folder, so the case is skipped
/// there.
#[test]
fn a_folder_that_cannot_be_listed_is_unsafe() {
    use std::os::unix::fs::PermissionsExt;
    for (folder, _) in BUCKETED {
        let copy = Copy::new();
        let at = copy.share.join(folder);
        fs::set_permissions(&at, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&at).is_ok() {
            fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
            eprintln!("skipped: this user lists a mode-000 folder");
            return;
        }
        let problem = share_check(&copy.master).unwrap_err();
        fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(problem.reason, ShareReason::TargetUnsafe, "{problem}");
        assert!(
            problem
                .message
                .starts_with(&format!("{} cannot be listed: ", at.display())),
            "{problem}"
        );
    }
}

/// The problem reads as its message, names its reason as the edits'
/// refusals do, and goes to JSON and back.
#[test]
fn the_problem_reads_as_its_message() {
    let copy = Copy::new();
    let missing = copy.root.path().join("none/master.db");
    let problem = share_check(&missing).unwrap_err();
    assert_eq!(problem.to_string(), problem.message);
    assert_eq!(problem.reason.as_str(), "share_missing");
    let error: &dyn std::error::Error = &problem;
    assert!(error.to_string().contains("is not a folder"));
    // In JSON: the reason in `snake_case`, and back.
    let json = serde_json::to_value(&problem).unwrap();
    assert_eq!(json["reason"], "share_missing");
    assert_eq!(json["message"], problem.message.as_str());
    assert_eq!(
        serde_json::from_value::<ShareProblem>(json).unwrap(),
        problem
    );
}
