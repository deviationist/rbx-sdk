//! `diff`: two libraries compared whole, through private copies: every
//! table (`contentFile`, `djmdMixerParam`, `djmdKey`, `agentRegistry` and
//! `djmdProperty` included), and the analysis files of every track whose
//! `.DAT` is in either library's share folder (in a working copy, only the
//! added tracks have files there). Read-only.
//!
//! Rows are matched by their `ID` column, or the first column when a table
//! has none; a table whose key values repeat is compared as a bag of rows. A
//! changed row is listed with its key, the columns that differ, and the row
//! as `--db` holds it (`row`), so a check can tell whose row it is (a
//! playlist entry's track and playlist).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use rbx_sdk::library::TableDump;
use rbx_sdk::summarize_analysis;
use serde_json::{json, Value};

use crate::{open, sha256, share_of, NO, YES};

/// The analysis files compared byte for byte, beside the `.DAT`.
const EXTENSIONS: [&str; 4] = ["DAT", "EXT", "2EX", "3EX"];

type Row = Vec<Option<String>>;

fn key_at(table: &TableDump) -> usize {
    table.columns.iter().position(|c| c == "ID").unwrap_or(0)
}

/// The rows by key, or `None` when a key repeats.
fn by_key(table: &TableDump) -> Option<BTreeMap<Option<String>, &Row>> {
    let at = key_at(table);
    let mut out = BTreeMap::new();
    for row in &table.rows {
        if out.insert(row.get(at).cloned().flatten(), row).is_some() {
            return None;
        }
    }
    Some(out)
}

fn row_json(columns: &[String], row: &Row) -> Value {
    Value::Object(
        columns
            .iter()
            .zip(row)
            .map(|(c, v)| (c.clone(), json!(v)))
            .collect(),
    )
}

/// `table` with only the `shared` columns, in that order.
fn project(table: &TableDump, shared: &[String]) -> TableDump {
    let at: Vec<usize> = shared
        .iter()
        .filter_map(|c| table.columns.iter().position(|x| x == c))
        .collect();
    TableDump {
        name: table.name.clone(),
        columns: shared.to_vec(),
        rows: table
            .rows
            .iter()
            .map(|r| at.iter().map(|&i| r.get(i).cloned().flatten()).collect())
            .collect(),
    }
}

/// One table's differences, `None` when it is the same. `a` is `--db`,
/// `b` is `--against`: "added" rows are in `a` only. Rows are compared over
/// the columns both sides have (`columns_compared`); a column only one side
/// has is listed, never compared.
fn table_diff(a: &TableDump, b: &TableDump) -> Option<Value> {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    let columns_a: BTreeSet<&String> = a.columns.iter().collect();
    let columns_b: BTreeSet<&String> = b.columns.iter().collect();
    let shared: Vec<String> = a
        .columns
        .iter()
        .filter(|c| columns_b.contains(c))
        .cloned()
        .collect();
    let (pa, pb) = (project(a, &shared), project(b, &shared));
    if let (Some(ka), Some(kb)) = (by_key(&pa), by_key(&pb)) {
        for (key, row) in &ka {
            match kb.get(key) {
                None => added.push(row_json(&shared, row)),
                Some(other) if other != row => {
                    let columns: serde_json::Map<String, Value> = shared
                        .iter()
                        .zip(row.iter().zip(other.iter()))
                        .filter(|(_, (x, y))| x != y)
                        .map(|(c, (x, y))| (c.clone(), json!({ "db": x, "against": y })))
                        .collect();
                    changed.push(json!({
                        "key": key,
                        "columns": columns,
                        "row": row_json(&shared, row),
                    }));
                }
                Some(_) => {}
            }
        }
        for (key, row) in &kb {
            if !ka.contains_key(key) {
                removed.push(row_json(&shared, row));
            }
        }
    } else {
        let mut bag: BTreeMap<&Row, i64> = BTreeMap::new();
        for row in &pa.rows {
            *bag.entry(row).or_default() += 1;
        }
        for row in &pb.rows {
            *bag.entry(row).or_default() -= 1;
        }
        for (row, n) in bag {
            let target = if n > 0 { &mut added } else { &mut removed };
            for _ in 0..n.unsigned_abs() {
                target.push(row_json(&shared, row));
            }
        }
    }
    let same_columns = a.columns == b.columns;
    if same_columns && added.is_empty() && removed.is_empty() && changed.is_empty() {
        return None;
    }
    Some(json!({
        "name": a.name,
        "columns_compared": shared,
        "columns_added": columns_a.difference(&columns_b).collect::<Vec<_>>(),
        "columns_removed": columns_b.difference(&columns_a).collect::<Vec<_>>(),
        "columns_reordered": !same_columns && columns_a == columns_b,
        "rows_added": added,
        "rows_removed": removed,
        "rows_changed": changed,
    }))
}

/// Live tracks' id and analysis path.
fn analysis_paths(tables: &[TableDump]) -> BTreeMap<String, String> {
    let Some(content) = tables.iter().find(|t| t.name == "djmdContent") else {
        return BTreeMap::new();
    };
    let at = |name: &str| content.columns.iter().position(|c| c == name);
    let (Some(id), Some(path)) = (at("ID"), at("AnalysisDataPath")) else {
        return BTreeMap::new();
    };
    let deleted = at("rb_local_deleted");
    content
        .rows
        .iter()
        .filter(|r| deleted.is_none_or(|d| crate::keys::live_value(r[d].as_deref())))
        .filter_map(|r| Some((r[id].clone()?, r[path].clone().filter(|p| !p.is_empty())?)))
        .collect()
}

/// A share-relative path under `share`, or `None` when it is not a plain one.
fn under(share: &Path, relative: &str) -> Option<std::path::PathBuf> {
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

fn file_facts(path: &Path) -> Value {
    match fs::read(path) {
        Ok(bytes) => json!({ "size": bytes.len(), "sha256": sha256::sha256_hex(&bytes) }),
        Err(_) => Value::Null,
    }
}

fn analysis_diff(
    share_a: &Path,
    share_b: &Path,
    paths_a: &BTreeMap<String, String>,
    paths_b: &BTreeMap<String, String>,
) -> (Vec<Value>, bool) {
    let mut out = Vec::new();
    let mut same = true;
    let ids: BTreeSet<&String> = paths_a.keys().chain(paths_b.keys()).collect();
    for id in ids {
        let path_a = paths_a.get(id);
        let path_b = paths_b.get(id);
        let present = |share: &Path, path: Option<&String>| {
            path.and_then(|p| under(share, p))
                .is_some_and(|f| f.is_file())
        };
        if !present(share_a, path_a) && !present(share_b, path_b) {
            continue;
        }
        let mut files = Vec::new();
        for ext in EXTENSIONS {
            let side = |share: &Path, path: Option<&String>| {
                path.and_then(|p| under(share, p))
                    .map_or(Value::Null, |dat| file_facts(&dat.with_extension(ext)))
            };
            let (a, b) = (side(share_a, path_a), side(share_b, path_b));
            let equal = a == b;
            same &= equal;
            files.push(json!({ "extension": ext, "db": a, "against": b, "same": equal }));
        }
        let summary = |share: &Path, path: Option<&String>| {
            path.map_or(Value::Null, |p| match summarize_analysis(share, p) {
                Ok(s) => serde_json::to_value(s).unwrap_or(Value::Null),
                Err(e) => json!({ "error": e.to_string() }),
            })
        };
        same &= path_a == path_b;
        out.push(json!({
            "id": id,
            "path": { "db": path_a, "against": path_b },
            "files": files,
            "db": summary(share_a, path_a),
            "against": summary(share_b, path_b),
        }));
    }
    (out, same)
}

pub fn run(db: &Path, against: &Path, passphrase: Option<&str>) -> Result<u8, String> {
    let read = |path: &Path| -> Result<Vec<TableDump>, String> {
        open(path, passphrase)?
            .tables()
            .map_err(|e| format!("cannot read the tables of {}: {e}", path.display()))
    };
    let a = read(db)?;
    let b = read(against)?;
    let names_a: BTreeSet<&str> = a.iter().map(|t| t.name.as_str()).collect();
    let names_b: BTreeSet<&str> = b.iter().map(|t| t.name.as_str()).collect();
    let mut tables = Vec::new();
    for ta in &a {
        if let Some(tb) = b.iter().find(|t| t.name == ta.name) {
            if let Some(d) = table_diff(ta, tb) {
                tables.push(d);
            }
        }
    }
    let only_db: Vec<&&str> = names_a.difference(&names_b).collect();
    let only_against: Vec<&&str> = names_b.difference(&names_a).collect();
    let (analysis, files_same) = analysis_diff(
        &share_of(db),
        &share_of(against),
        &analysis_paths(&a),
        &analysis_paths(&b),
    );
    let identical =
        tables.is_empty() && only_db.is_empty() && only_against.is_empty() && files_same;
    crate::print(&json!({
        "db": crate::shown(db),
        "against": crate::shown(against),
        "identical": identical,
        "tables_compared": names_a.intersection(&names_b).count(),
        "tables_only_in_db": only_db,
        "tables_only_in_against": only_against,
        "tables": tables,
        "analysis": analysis,
    }));
    Ok(if identical { YES } else { NO })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(columns: &[&str], rows: &[&[Option<&str>]]) -> TableDump {
        TableDump {
            name: "t".into(),
            columns: columns.iter().map(ToString::to_string).collect(),
            rows: rows
                .iter()
                .map(|r| r.iter().map(|v| v.map(ToString::to_string)).collect())
                .collect(),
        }
    }

    #[test]
    fn rows_are_matched_by_id() {
        let a = dump(
            &["ID", "v"],
            &[&[Some("1"), Some("x")], &[Some("2"), Some("y")]],
        );
        let b = dump(&["ID", "v"], &[&[Some("1"), Some("z")], &[Some("3"), None]]);
        let d = table_diff(&a, &b).unwrap();
        assert_eq!(d["rows_added"][0]["ID"], "2");
        assert_eq!(d["rows_removed"][0]["ID"], "3");
        assert_eq!(d["rows_changed"][0]["key"], "1");
        assert_eq!(d["rows_changed"][0]["columns"]["v"]["db"], "x");
        assert_eq!(d["rows_changed"][0]["row"], json!({ "ID": "1", "v": "x" }));
        assert!(table_diff(&a, &a).is_none());
    }

    #[test]
    fn rows_are_compared_over_the_columns_both_sides_have() {
        let a = dump(
            &["ID", "v", "extra"],
            &[
                &[Some("1"), Some("x"), Some("e")],
                &[Some("2"), Some("y"), None],
            ],
        );
        let b = dump(
            &["ID", "v"],
            &[&[Some("1"), Some("x")], &[Some("2"), Some("z")]],
        );
        let d = table_diff(&a, &b).unwrap();
        assert_eq!(d["columns_compared"], json!(["ID", "v"]));
        assert_eq!(d["columns_added"], json!(["extra"]));
        assert_eq!(d["rows_changed"].as_array().unwrap().len(), 1);
        assert_eq!(d["rows_changed"][0]["key"], "2");
        assert_eq!(d["rows_changed"][0]["columns"]["v"]["db"], "y");
        assert!(d["rows_changed"][0]["columns"].get("extra").is_none());
        // Same shared values: still a difference (the columns), no row.
        let b = dump(
            &["ID", "v"],
            &[&[Some("1"), Some("x")], &[Some("2"), Some("y")]],
        );
        let d = table_diff(&a, &b).unwrap();
        assert_eq!(d["rows_changed"].as_array().unwrap().len(), 0);
        assert_eq!(d["columns_added"], json!(["extra"]));
    }

    #[test]
    fn repeated_keys_are_compared_as_a_bag() {
        let a = dump(
            &["k", "v"],
            &[&[Some("1"), Some("x")], &[Some("1"), Some("x")]],
        );
        let b = dump(&["k", "v"], &[&[Some("1"), Some("x")]]);
        let d = table_diff(&a, &b).unwrap();
        assert_eq!(d["rows_added"].as_array().unwrap().len(), 1);
        assert!(table_diff(&a, &a).is_none());
    }

    #[test]
    fn a_path_that_leaves_the_share_is_not_followed() {
        let share = Path::new("/s");
        assert!(under(share, "/PIONEER/USBANLZ/a/b/ANLZ0000.DAT").is_some());
        assert!(under(share, "/PIONEER/../x").is_none());
        assert!(under(share, "").is_none());
        assert!(under(share, "a\\b").is_none());
    }
}
