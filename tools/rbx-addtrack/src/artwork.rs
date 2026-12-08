//! `artwork-check` and `share-check`: the SDK's two reads an artwork edit
//! makes first (`check_artwork_image`, `share_check`), so `artwork.sh` asks
//! the same code the write asks; and the artwork parts of `readback` (the
//! files of a track's artwork folder) and of `diff` (the tree of
//! `share/PIONEER/Artwork` on both sides). An artwork set or clear itself
//! goes through `edit --set artwork=<path>` (`edit.rs`). Read-only:
//! `docs/library-edits.md`, *Artwork* and *Test copies*.
//!
//! Nothing here follows a link: entries are stat'ed with
//! `symlink_metadata`, a link is reported as a link (with its target, as
//! read), and only regular files are read.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::{check_artwork_image, share_check};
use serde_json::{json, Value};

use crate::{print, sha256, shown, NO, YES};

/// The share's artwork folder, share-relative.
const ARTWORK: &str = "PIONEER/Artwork";

/// `artwork-check --image <file>`: the SDK's image check. Taken is yes (with
/// its facts), refused is no (with its reason and message).
pub fn check(image: &Path) -> u8 {
    match check_artwork_image(image) {
        Ok(facts) => {
            print(&json!({ "image": shown(image), "status": "ok", "facts": facts }));
            YES
        }
        Err(refusal) => {
            print(&json!({
                "image": shown(image),
                "status": "refused",
                "reason": refusal.reason,
                "message": refusal.message,
            }));
            NO
        }
    }
}

/// `share-check --db <file>`: the SDK's share guard. A share an artwork set
/// may write into is yes; `share_missing` or `target_unsafe` is no.
pub fn share(db: &Path) -> u8 {
    match share_check(db) {
        Ok(share) => {
            print(&json!({ "db": shown(db), "ok": true, "share": shown(&share) }));
            YES
        }
        Err(problem) => {
            print(&json!({
                "db": shown(db),
                "ok": false,
                "reason": problem.reason,
                "message": problem.message,
            }));
            NO
        }
    }
}

/// A share-relative path under `share`, or `None` when it is not a plain
/// one (empty, a `.` or `..` name, an empty name, a backslash).
pub fn under(share: &Path, relative: &str) -> Option<PathBuf> {
    let rel = relative.trim_start_matches('/');
    if rel.is_empty()
        || rel.contains('\\')
        || rel
            .split('/')
            .any(|n| n.is_empty() || n == "." || n == "..")
    {
        return None;
    }
    Some(share.join(rel))
}

/// What an entry is, by its own metadata (a link is not followed).
fn kind_of(meta: &fs::Metadata) -> &'static str {
    let t = meta.file_type();
    if t.is_symlink() {
        "link"
    } else if t.is_dir() {
        "folder"
    } else if t.is_file() {
        "file"
    } else {
        "other"
    }
}

/// A regular file's size and SHA-256, read whole.
fn file_facts(path: &Path) -> Value {
    match fs::read(path) {
        Ok(bytes) => json!({
            "kind": "file",
            "size": bytes.len(),
            "sha256": sha256::sha256_hex(&bytes),
        }),
        Err(e) => json!({ "kind": "file", "error": e.to_string() }),
    }
}

/// Whether a name is one the image check takes by its extension.
fn image_named(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png"].iter().any(|e| lower.ends_with(e))
}

/// The `artwork` part of a `readback` entry, for a track whose
/// `artwork_path` is `path`: the folder that holds the file and, when it is
/// a plain folder in the copy's share, each entry of it, in name order; a
/// regular file with its size and SHA-256 and, for a JPEG or PNG name, the
/// width and height the image check reads. A copy whose share lacks the
/// folder (a base taken from a library whose share was not copied) gives
/// `present: false`.
pub fn readback(share: &Path, path: &str) -> Value {
    let Some(file) = under(share, path) else {
        return json!({ "path": path, "error": "not a plain share-relative path" });
    };
    let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let shown_folder = path
        .rsplit_once('/')
        .map_or_else(String::new, |(f, _)| f.to_string());
    let present = fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_dir());
    let mut files = Vec::new();
    if present {
        let mut names: Vec<String> = match fs::read_dir(&folder) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(e) => {
                return json!({ "path": path, "folder": shown_folder, "present": true,
                               "error": format!("cannot list the folder: {e}") })
            }
        };
        names.sort();
        for name in names {
            let at = folder.join(&name);
            let Ok(meta) = fs::symlink_metadata(&at) else {
                files.push(json!({ "name": name, "kind": "gone" }));
                continue;
            };
            let mut entry = if meta.file_type().is_file() {
                file_facts(&at)
            } else {
                json!({ "kind": kind_of(&meta) })
            };
            entry["name"] = json!(name);
            if meta.file_type().is_file() && image_named(&name) {
                let absolute = std::path::absolute(&at).unwrap_or(at);
                match check_artwork_image(&absolute) {
                    Ok(facts) => {
                        entry["width"] = json!(facts.width);
                        entry["height"] = json!(facts.height);
                    }
                    Err(refusal) => entry["image_refused"] = json!(refusal.reason),
                }
            }
            files.push(entry);
        }
    }
    json!({ "path": path, "folder": shown_folder, "present": present, "files": files })
}

/// Every entry under `share/PIONEER/Artwork` but folders, by share-relative
/// path (`/PIONEER/Artwork/...`): a regular file with its size and
/// SHA-256, a link with its target, anything else by its kind. No artwork
/// folder is an empty tree; one that is not a plain folder is an entry.
pub fn tree(share: &Path) -> Result<BTreeMap<String, Value>, String> {
    let mut out = BTreeMap::new();
    let root = share.join(ARTWORK);
    if let Err(e) = fs::symlink_metadata(&root) {
        if e.kind() == std::io::ErrorKind::NotFound {
            return Ok(out);
        }
    }
    let mut stack = vec![(root, format!("/{ARTWORK}"))];
    while let Some((at, name)) = stack.pop() {
        let meta = fs::symlink_metadata(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        let t = meta.file_type();
        if t.is_dir() {
            let entries =
                fs::read_dir(&at).map_err(|e| format!("cannot list {}: {e}", at.display()))?;
            for entry in entries {
                let entry = entry.map_err(|e| format!("cannot list {}: {e}", at.display()))?;
                let child = entry.file_name().to_string_lossy().into_owned();
                stack.push((entry.path(), format!("{name}/{child}")));
            }
        } else if t.is_file() {
            out.insert(name, file_facts(&at));
        } else if t.is_symlink() {
            let target = fs::read_link(&at).map_or(Value::Null, |p| json!(shown(&p)));
            out.insert(name, json!({ "kind": "link", "target": target }));
        } else {
            out.insert(name, json!({ "kind": kind_of(&meta) }));
        }
    }
    Ok(out)
}

/// The two trees compared: the entries only `--db`'s share has (`added`),
/// only `--against`'s (`removed`), and the ones that differ (`changed`);
/// and whether they are the same.
pub fn diff(share_db: &Path, share_against: &Path) -> (Value, bool) {
    let (a, b) = match (tree(share_db), tree(share_against)) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => {
            let errors: Vec<String> = [a.err(), b.err()].into_iter().flatten().collect();
            return (json!({ "error": errors.join("; ") }), false);
        }
    };
    let with_path = |path: &String, entry: &Value| {
        let mut e = entry.clone();
        e["path"] = json!(path);
        e
    };
    let added: Vec<Value> = a
        .iter()
        .filter(|(p, _)| !b.contains_key(*p))
        .map(|(p, e)| with_path(p, e))
        .collect();
    let removed: Vec<Value> = b
        .iter()
        .filter(|(p, _)| !a.contains_key(*p))
        .map(|(p, e)| with_path(p, e))
        .collect();
    let changed: Vec<Value> = a
        .iter()
        .filter_map(|(p, e)| {
            b.get(p)
                .filter(|other| *other != e)
                .map(|other| json!({ "path": p, "db": e, "against": other }))
        })
        .collect();
    let same = added.is_empty() && removed.is_empty() && changed.is_empty();
    (
        json!({ "added": added, "removed": removed, "changed": changed }),
        same,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_leaves_the_share_is_not_followed() {
        let share = Path::new("/s");
        assert!(under(share, "/PIONEER/Artwork/abc/x/artwork.png").is_some());
        assert!(under(share, "/PIONEER/../x").is_none());
        assert!(under(share, "").is_none());
        assert!(under(share, "a\\b").is_none());
        assert!(under(share, "/a//b").is_none());
    }

    #[test]
    fn the_tree_lists_files_and_links_and_no_folder_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let share = tmp.path().join("share");
        fs::create_dir_all(&share).unwrap();
        assert!(tree(&share).unwrap().is_empty(), "no artwork folder");
        let art = share.join(ARTWORK);
        fs::create_dir_all(art.join("abc/u1")).unwrap();
        fs::write(art.join("abc/u1/artwork.png"), b"png").unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, art.join("def")).unwrap();
        let t = tree(&share).unwrap();
        assert_eq!(
            t.keys().collect::<Vec<_>>(),
            [
                "/PIONEER/Artwork/abc/u1/artwork.png",
                "/PIONEER/Artwork/def"
            ]
        );
        assert_eq!(t["/PIONEER/Artwork/abc/u1/artwork.png"]["size"], 3);
        assert_eq!(t["/PIONEER/Artwork/def"]["kind"], "link");
    }

    #[test]
    fn the_diff_names_what_came_went_and_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        for (side, files) in [
            (
                &a,
                &[("x/1/artwork.png", "one"), ("x/2/artwork.jpg", "new")][..],
            ),
            (
                &b,
                &[("x/1/artwork.png", "ONE"), ("x/3/artwork.jpg", "old")],
            ),
        ] {
            for (rel, body) in files {
                let path = side.join(ARTWORK).join(rel);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, body).unwrap();
            }
        }
        let (d, same) = diff(&a, &b);
        assert!(!same);
        assert_eq!(d["added"][0]["path"], "/PIONEER/Artwork/x/2/artwork.jpg");
        assert_eq!(d["removed"][0]["path"], "/PIONEER/Artwork/x/3/artwork.jpg");
        assert_eq!(d["changed"][0]["path"], "/PIONEER/Artwork/x/1/artwork.png");
        let (_, same) = diff(&a, &a);
        assert!(same);
    }

    #[test]
    fn readback_lists_the_folder_and_says_when_it_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let share = tmp.path().join("share");
        let folder = share.join(ARTWORK).join("abc/u1");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("artwork.png"),
            rbx_sdk::testing::png_image(30, 10),
        )
        .unwrap();
        fs::write(folder.join("notes.txt"), b"x").unwrap();
        let r = readback(&share, "/PIONEER/Artwork/abc/u1/artwork.png");
        assert_eq!(r["present"], true);
        assert_eq!(r["folder"], "/PIONEER/Artwork/abc/u1");
        assert_eq!(r["files"][0]["name"], "artwork.png");
        assert_eq!(
            (&r["files"][0]["width"], &r["files"][0]["height"]),
            (&json!(30), &json!(10))
        );
        assert_eq!(r["files"][1]["name"], "notes.txt");
        assert!(r["files"][1].get("width").is_none());
        let r = readback(&share, "/PIONEER/Artwork/fff/u9/artwork.jpg");
        assert_eq!(r["present"], false);
        assert_eq!(r["files"], json!([]));
        assert!(readback(&share, "/PIONEER/../x.png").get("error").is_some());
    }
}
