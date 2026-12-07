//! `my-tags`: the SDK's `edit_my_tags` on a working copy, so `edit.sh`
//! changes a track's My Tags as rb does, and the My Tag catalog a script
//! takes its tag ids from (`docs/library-edits.md`, *My Tags*).
//!
//! `my-tags --id <id> --op replace|add|remove <tag id>...` makes one
//! `edit_my_tags` call. No tag is a call too: a replace with none clears the
//! track's tags, an add or a remove with none writes nothing. `my-tags
//! --list` reads the catalog through a private copy and writes nothing.

use std::path::Path;

use rbx_sdk::{edit_my_tags, AccessMode, EditTrackOptions, MyTagEdit, MyTagOp, MyTagsOutcome};
use serde_json::json;

use crate::{open, passphrase, path_map, print, shown, Args, ERROR, NO, YES};

/// `--op`, parsed.
fn op(args: &Args) -> Result<MyTagOp, String> {
    let name = args.op.as_deref().ok_or("my-tags needs --op")?;
    MyTagOp::parse(name).ok_or_else(|| {
        let names: Vec<&str> = MyTagOp::ALL.iter().map(|o| o.as_str()).collect();
        format!("--op wants one of {}, not `{name}`", names.join(", "))
    })
}

/// The command line's shape: `--list` alone, or `--id` and `--op` with the
/// tag ids.
pub fn check(args: &Args) -> Result<(), String> {
    if args.on("--list") {
        if args.id.is_some()
            || args.op.is_some()
            || args.path_map.is_some()
            || !args.rest.is_empty()
        {
            return Err("my-tags --list takes only --db and --passphrase-file".into());
        }
        return Ok(());
    }
    if args.id.is_none() {
        return Err("my-tags needs --id (or --list)".into());
    }
    op(args).map(|_| ())
}

pub fn run(args: &Args, db: &Path) -> Result<u8, String> {
    if args.on("--list") {
        return list(args, db);
    }
    let id = args.id.as_deref().ok_or("my-tags needs --id")?;
    let edit = MyTagEdit {
        op: op(args)?,
        tags: args.rest.clone(),
    };
    let options = EditTrackOptions {
        // An edit of the working copy the scripts made. `edit_my_tags`
        // itself refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        path_map: path_map(args)?,
        passphrase: passphrase(args)?,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let outcome = edit_my_tags(db, id, &edit, &options);
    let code = code_of(&outcome);
    print(&json!({
        "db": shown(db),
        "id": id,
        "outcome": serde_json::to_value(&outcome).map_err(|e| e.to_string())?,
    }));
    Ok(code)
}

/// Edited (changed or not) is yes; refused is no; failed is an error.
fn code_of(outcome: &MyTagsOutcome) -> u8 {
    match outcome {
        MyTagsOutcome::Edited(_) => YES,
        MyTagsOutcome::Refused(_) => NO,
        MyTagsOutcome::Failed(_) => ERROR,
    }
}

/// `my-tags --list`: the catalog, categories and their tags in their order.
fn list(args: &Args, db: &Path) -> Result<u8, String> {
    let library = open(db, passphrase(args)?.as_deref())?;
    let categories = library
        .my_tags()
        .map_err(|e| format!("cannot read the My Tag catalog: {e}"))?;
    print(&json!({
        "db": shown(db),
        "categories": serde_json::to_value(&categories).map_err(|e| e.to_string())?,
    }));
    Ok(YES)
}

#[cfg(test)]
mod tests {
    use crate::parse;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn my_tags_takes_an_id_an_op_and_the_tags() {
        let a = parse(
            "my-tags",
            &argv(&["--db", "x", "--id", "10000", "--op", "add", "2", "3"]),
        )
        .unwrap();
        assert_eq!(a.id.as_deref(), Some("10000"));
        assert_eq!(super::op(&a).unwrap(), rbx_sdk::MyTagOp::Add);
        assert_eq!(a.rest, ["2", "3"]);
        // No tag is a call: a replace with none clears.
        let a = parse(
            "my-tags",
            &argv(&["--db", "x", "--id", "1", "--op", "replace"]),
        )
        .unwrap();
        assert_eq!(a.rest, Vec::<String>::new());
        for bad in [
            &["--db", "x", "--op", "add", "2"][..],
            &["--db", "x", "--id", "1", "2"],
            &["--db", "x", "--id", "1", "--op", "toggle", "2"],
            &["--id", "1", "--op", "add", "2"],
            &["--db", "x", "--id", "1", "--op", "add", "--set", "genre=a"],
            &["--db", "x", "--id", "1", "--op", "add", "--folder"],
        ] {
            assert!(parse("my-tags", &argv(bad)).is_err(), "{bad:?}");
        }
        let e = parse(
            "my-tags",
            &argv(&["--db", "x", "--id", "1", "--op", "toggle"]),
        )
        .unwrap_err();
        assert!(e.contains("replace, add, remove"), "{e}");
    }

    #[test]
    fn the_catalog_is_listed_alone() {
        let a = parse("my-tags", &argv(&["--db", "x", "--list", "--json"])).unwrap();
        assert!(a.on("--list"));
        for bad in [
            &["--db", "x", "--list", "--id", "1"][..],
            &["--db", "x", "--list", "--op", "add"],
            &["--db", "x", "--list", "2"],
            &["--db", "x", "--list", "--path-map", "a=b"],
            &["--list"],
        ] {
            assert!(parse("my-tags", &argv(bad)).is_err(), "{bad:?}");
        }
    }
}
