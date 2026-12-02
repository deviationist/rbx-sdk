//! The golden files under `$RBX_GOLDEN_DIR`. They name private files and
//! derive from copyrighted audio, so they are never committed.
#![allow(dead_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use std::collections::BTreeMap;

use rbx_sdk::{AnalyzeOptions, FileOutcome};
use serde::{Deserialize, Serialize};

/// `corpus.json`: a frozen list with a fingerprint per file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Corpus {
    pub version: u32,
    pub entries: Vec<CorpusEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorpusEntry {
    /// Relative to `RBX_GOLDEN_AUDIO_ROOT`.
    pub path: String,
    pub size: u64,
    pub mtime_ns: i64,
    /// Overrides path and name matching in `reference`.
    pub content_id: Option<String>,
}

/// A file's size and modification time when it was baselined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub size: u64,
    pub mtime_ns: i64,
}

/// `baselines/<upstream-tag>/<set>.json`. Old baselines are kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    pub version: u32,
    pub sdk_version: String,
    pub upstream_tag: String,
    /// `default` or `rbxport`.
    pub set: String,
    pub options: AnalyzeOptions,
    pub created: String,
    pub results: BTreeMap<String, BaselineResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaselineResult {
    pub fingerprint: Fingerprint,
    pub outcome: FileOutcome,
}

/// `reference.json`: what a library copy says about the corpus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub version: u32,
    pub created: String,
    /// Always `"master.db copy"`.
    pub source: String,
    pub entries: BTreeMap<String, ReferenceEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReferenceEntry {
    Matched {
        content_id: String,
        /// Which rule matched: `content_id`, `path_map` or `name_size`.
        matched_by: String,
        bpm_x100: Option<u32>,
        key: Option<String>,
    },
    Unmatched {
        unmatched: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_round_trips() {
        let c = Corpus {
            version: 1,
            entries: vec![CorpusEntry {
                path: "a/b.flac".into(),
                size: 10,
                mtime_ns: 5,
                content_id: None,
            }],
        };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Corpus>(&json).unwrap(), c);
    }

    #[test]
    fn reference_entries_round_trip_untagged() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "a".to_string(),
            ReferenceEntry::Matched {
                content_id: "1".into(),
                matched_by: "name_size".into(),
                bpm_x100: Some(12800),
                key: Some("Am".into()),
            },
        );
        entries.insert(
            "b".to_string(),
            ReferenceEntry::Unmatched {
                unmatched: "ambiguous".into(),
            },
        );
        let r = Reference {
            version: 1,
            created: "2026-01-01".into(),
            source: "master.db copy".into(),
            entries,
        };
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Reference>(&json).unwrap(), r);
    }
}
