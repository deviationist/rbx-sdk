//! My Tags: the library's catalog, and a track's tags named through it
//! (`docs/library.md`, *Lists for an edit form*).
//!
//! Both are upstream's reads, as upstream's app makes them for its Info
//! tab; the SDK runs no SQL of its own here:
//!
//! - the catalog is `rbl_db::export_info::my_tags` (rbl-db
//!   `export_info.rs:38`: every live `djmdMyTag` row, categories first by
//!   `Seq` then `ID`, then the tags likewise), grouped as the app's
//!   `track_lookups` groups it (`src-tauri/src/details.rs:268`, the loop at
//!   `:276-286`): a row of `Attribute` 1 is a category, a row of
//!   `Attribute` 0 a tag of the category its `ParentID` names. A tag whose
//!   category is not listed (deleted, or no category at all) and a row of
//!   any other `Attribute` are left out, as the app leaves them out;
//! - a track's tag ids are the `my_tags` of upstream's details read
//!   (`rbl_db::Library::track_details`, rbl-db `details.rs:323`, filled by
//!   `my_tags_of`, `:511`: the `MyTagID` of each live `djmdSongMyTag` row of
//!   the track, as stored), which the app's `track_details` command gives
//!   its Info tab (`src-tauri/src/details.rs:101`, `:159`). They are named
//!   through the catalog.

use rbl_db::export_info::MyTagRow;

use super::model::{MyTag, MyTagCategory, MyTagRef};
use super::open::guard;
use crate::error::LibraryError;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// The catalog of `db`: upstream's read, grouped.
///
/// A failed read is `Unreadable`, with upstream's message; a panic in it is
/// `Internal`. A library without the `djmdMyTag` table has an empty
/// catalog (upstream's read checks for the table).
pub(super) fn catalog(db: &rbl_db::Library) -> Result<Vec<MyTagCategory>, LibraryError> {
    let rows = guard("reading the My Tags", || {
        rbl_db::export_info::my_tags(db.connection())
    })?
    .map_err(|e| LibraryError::Unreadable(format!("cannot read the My Tags: {e}")))?;
    Ok(group(&rows))
}

/// Upstream's rows as categories with their tags, as upstream's app groups
/// them: the categories in the rows' order, each tag under the first
/// category whose id is its `ParentID`, in the rows' order.
fn group(rows: &[MyTagRow]) -> Vec<MyTagCategory> {
    let mut categories: Vec<MyTagCategory> = rows
        .iter()
        .filter(|row| row.attribute == 1)
        .map(|row| MyTagCategory {
            schema_version: LIBRARY_SCHEMA_VERSION,
            id: row.id.clone(),
            name: row.name.clone(),
            tags: Vec::new(),
        })
        .collect();
    for tag in rows.iter().filter(|row| row.attribute == 0) {
        if let Some(category) = categories.iter_mut().find(|c| c.id == tag.parent) {
            category.tags.push(MyTag {
                id: tag.id.clone(),
                name: tag.name.clone(),
            });
        }
    }
    categories
}

/// The tags of `catalog` whose ids are among `ids`, each once, in the
/// catalog's order, with their category's name. An id the catalog does not
/// list as a tag is left out.
pub(super) fn refs(catalog: &[MyTagCategory], ids: &[String]) -> Vec<MyTagRef> {
    catalog
        .iter()
        .flat_map(|category| {
            category
                .tags
                .iter()
                .filter(|tag| ids.contains(&tag.id))
                .map(|tag| MyTagRef {
                    id: tag.id.clone(),
                    name: tag.name.clone(),
                    category: category.name.clone(),
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, seq: i64, name: &str, attribute: i64, parent: &str) -> MyTagRow {
        MyTagRow {
            id: id.into(),
            seq,
            name: name.into(),
            attribute,
            parent: parent.into(),
        }
    }

    fn tag(id: &str, name: &str) -> MyTag {
        MyTag {
            id: id.into(),
            name: name.into(),
        }
    }

    fn category(id: &str, name: &str, tags: Vec<MyTag>) -> MyTagCategory {
        MyTagCategory {
            schema_version: LIBRARY_SCHEMA_VERSION,
            id: id.into(),
            name: name.into(),
            tags,
        }
    }

    /// Upstream's order kept: categories as the rows give them, each tag
    /// under its category in the rows' order. A tag of no listed category
    /// and a row of another `Attribute` are left out; two tags with one
    /// name, and two categories with one name, are both kept.
    #[test]
    fn rows_are_grouped_as_upstreams_app_groups_them() {
        let rows = [
            row("2", 1, "Mood", 1, "root"),
            row("1", 2, "Mood", 1, "root"),
            row("9", 3, "Odd", 2, "root"),
            row("11", 1, "deep", 0, "1"),
            row("21", 1, "warm", 0, "2"),
            row("12", 2, "deep", 0, "1"),
            row("31", 1, "lost", 0, "gone"),
            row("22", 2, "odd child", 2, "2"),
            row("23", 3, "", 0, "2"),
        ];
        assert_eq!(
            group(&rows),
            [
                category("2", "Mood", vec![tag("21", "warm"), tag("23", "")]),
                category("1", "Mood", vec![tag("11", "deep"), tag("12", "deep")]),
            ]
        );
        assert_eq!(group(&[]), []);
    }

    #[test]
    fn refs_are_in_the_catalogs_order_each_once() {
        let catalog = [
            category(
                "1",
                "Situation",
                vec![tag("11", "Peak"), tag("12", "Warm-up")],
            ),
            category("2", "Genre", vec![tag("21", "Deep"), tag("22", "Deep")]),
        ];
        let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(ToString::to_string).collect() };
        let named = |id: &str, name: &str, category: &str| MyTagRef {
            id: id.into(),
            name: name.into(),
            category: category.into(),
        };
        assert_eq!(
            refs(&catalog, &ids(&["22", "12", "unknown", "1", "11", "12"])),
            [
                named("11", "Peak", "Situation"),
                named("12", "Warm-up", "Situation"),
                named("22", "Deep", "Genre"),
            ]
        );
        assert_eq!(refs(&catalog, &[]), []);
        assert_eq!(refs(&[], &ids(&["11"])), []);
    }
}
