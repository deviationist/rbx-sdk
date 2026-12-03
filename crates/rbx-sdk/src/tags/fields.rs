//! The writable fields, the changes a caller asks for, and their validation.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::access::AccessMode;
use crate::error::TagError;

/// The fields a caller may write. The name is `snake_case`, in the JSON and
/// on a command line (`FromStr`, `Display`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    OriginalArtist,
    Composer,
    Remixer,
    Lyricist,
    Subtitle,
    Isrc,
    Genre,
    Label,
    Comment,
    Year,
    ReleaseDate,
    TrackNumber,
    DiscNumber,
    Bpm,
    Key,
}

impl TagField {
    /// Every writable field, in declaration order.
    pub const ALL: [TagField; 19] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::AlbumArtist,
        Self::OriginalArtist,
        Self::Composer,
        Self::Remixer,
        Self::Lyricist,
        Self::Subtitle,
        Self::Isrc,
        Self::Genre,
        Self::Label,
        Self::Comment,
        Self::Year,
        Self::ReleaseDate,
        Self::TrackNumber,
        Self::DiscNumber,
        Self::Bpm,
        Self::Key,
    ];

    /// The `snake_case` name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::AlbumArtist => "album_artist",
            Self::OriginalArtist => "original_artist",
            Self::Composer => "composer",
            Self::Remixer => "remixer",
            Self::Lyricist => "lyricist",
            Self::Subtitle => "subtitle",
            Self::Isrc => "isrc",
            Self::Genre => "genre",
            Self::Label => "label",
            Self::Comment => "comment",
            Self::Year => "year",
            Self::ReleaseDate => "release_date",
            Self::TrackNumber => "track_number",
            Self::DiscNumber => "disc_number",
            Self::Bpm => "bpm",
            Self::Key => "key",
        }
    }
}

impl fmt::Display for TagField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TagField {
    type Err = TagError;

    fn from_str(s: &str) -> Result<Self, TagError> {
        Self::ALL
            .into_iter()
            .find(|field| field.as_str() == s)
            .ok_or_else(|| TagError::UnknownField(s.to_string()))
    }
}

/// What to do with one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagValue {
    /// Write this value (validated, and in its written form: a BPM of `128.00`
    /// is held as `128`).
    Set(String),
    /// Remove the field.
    Clear,
}

/// The changes one write applies: at most one action per field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagChanges(BTreeMap<TagField, TagValue>);

impl TagChanges {
    /// An empty set of changes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `field` to `value`, validated by the field's rule. A second `set`
    /// of the same field replaces the first; setting a field that is already
    /// cleared is an error.
    pub fn set(&mut self, field: TagField, value: &str) -> Result<(), TagError> {
        let value = validate(field, value)?;
        if self.0.get(&field) == Some(&TagValue::Clear) {
            return Err(conflict(field));
        }
        self.0.insert(field, TagValue::Set(value));
        Ok(())
    }

    /// Clears `field`. Clearing a field that is already set is an error.
    pub fn clear(&mut self, field: TagField) -> Result<(), TagError> {
        if matches!(self.0.get(&field), Some(TagValue::Set(_))) {
            return Err(conflict(field));
        }
        self.0.insert(field, TagValue::Clear);
        Ok(())
    }

    /// Parses `field=value` (split at the first `=`) and sets it.
    pub fn parse_set(&mut self, spec: &str) -> Result<(), TagError> {
        let Some((name, value)) = spec.split_once('=') else {
            return Err(TagError::InvalidValue {
                field: spec.to_string(),
                message: "expected field=value".into(),
            });
        };
        let field: TagField = name.parse()?;
        self.set(field, value)
    }

    /// True when nothing is to change.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `Ok(self)` when something is to change, else the usage error to report
    /// for an empty set: `TagError::InvalidValue` with field `changes`
    /// (`invalid_options` in the JSON). Call it before a write instead of
    /// building that error by hand.
    pub fn require_non_empty(&self) -> Result<&Self, TagError> {
        if self.is_empty() {
            Err(TagError::InvalidValue {
                field: "changes".into(),
                message: "no changes given".into(),
            })
        } else {
            Ok(self)
        }
    }

    /// How many fields change.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// What is asked of `field`, if anything.
    #[must_use]
    pub fn get(&self, field: TagField) -> Option<&TagValue> {
        self.0.get(&field)
    }

    /// The changes, in field order.
    pub fn iter(&self) -> impl Iterator<Item = (TagField, &TagValue)> {
        self.0.iter().map(|(field, value)| (*field, value))
    }
}

/// Options for a write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WriteOptions {
    /// Build and check the candidate in a private temp folder, report, and
    /// leave the file alone.
    pub dry_run: bool,
    /// Compare and swap: write only while each named field still reads as
    /// given (`None` = absent). Checked under the write lock and again before
    /// the rename.
    pub expect: BTreeMap<TagField, Option<String>>,
    /// Whether the call may write. Read-only by default: a write needs
    /// [`AccessMode::ReadWrite`] here **and** the `write` feature. Read-only
    /// refuses every call, dry runs included (`docs/access.md`).
    pub access: AccessMode,
}

fn invalid(field: TagField, message: &str) -> TagError {
    TagError::InvalidValue {
        field: field.to_string(),
        message: message.to_string(),
    }
}

fn conflict(field: TagField) -> TagError {
    invalid(field, "cannot be both set and cleared in one call")
}

/// Checks `value` against the field's rule and returns it in its written
/// form.
pub(crate) fn validate(field: TagField, value: &str) -> Result<String, TagError> {
    match field {
        TagField::Year => number(field, value, 1, 9999).map(|y| format!("{y:0>4}")),
        TagField::TrackNumber | TagField::DiscNumber => number(field, value, 1, 65535),
        TagField::ReleaseDate => {
            if valid_date(value) {
                Ok(value.to_string())
            } else {
                Err(invalid(field, "expected a valid date, YYYY-MM-DD"))
            }
        }
        TagField::Bpm => bpm(field, value),
        _ => text(field, value),
    }
}

fn text(field: TagField, value: &str) -> Result<String, TagError> {
    if value.is_empty() {
        return Err(invalid(
            field,
            "empty value (use clear to remove the field)",
        ));
    }
    if value.contains('\0') {
        return Err(invalid(field, "contains a NUL character"));
    }
    Ok(value.to_string())
}

fn number(field: TagField, value: &str, min: u32, max: u32) -> Result<String, TagError> {
    let digits_only = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    match value.parse::<u32>() {
        Ok(n) if digits_only && (min..=max).contains(&n) => Ok(n.to_string()),
        _ => Err(invalid(
            field,
            &format!("expected a whole number, {min} to {max}"),
        )),
    }
}

/// 20 to 400, at most two decimals, trailing zeros trimmed.
fn bpm(field: TagField, value: &str) -> Result<String, TagError> {
    let bad = || invalid(field, "expected a number, 20 to 400, at most 2 decimals");
    let (whole, frac) = value.split_once('.').unwrap_or((value, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let dangling_dot = value.contains('.') && frac.is_empty();
    if whole.is_empty() || dangling_dot || !digits(whole) || !digits(frac) || frac.len() > 2 {
        return Err(bad());
    }
    let whole_n: u32 = whole.parse().map_err(|_| bad())?;
    let frac_n: u32 = if frac.is_empty() {
        0
    } else {
        frac.parse().map_err(|_| bad())?
    };
    // Hundredths, exactly: no floating point in the range check.
    let hundredths = whole_n
        .checked_mul(100)
        .and_then(|w| w.checked_add(frac_n * if frac.len() == 1 { 10 } else { 1 }))
        .ok_or_else(bad)?;
    if !(2000..=40000).contains(&hundredths) {
        return Err(bad());
    }
    let (w, f) = (hundredths / 100, hundredths % 100);
    Ok(match (f / 10, f % 10) {
        (0, 0) => w.to_string(),
        (tens, 0) => format!("{w}.{tens}"),
        (tens, ones) => format!("{w}.{tens}{ones}"),
    })
}

fn valid_date(value: &str) -> bool {
    let b = value.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let s = &value[range];
        s.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    let (Some(year), Some(month), Some(day)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(field: TagField, value: &str) -> Result<String, TagError> {
        let mut changes = TagChanges::new();
        changes.set(field, value)?;
        match changes.get(field) {
            Some(TagValue::Set(v)) => Ok(v.clone()),
            other => panic!("not set: {other:?}"),
        }
    }

    #[test]
    fn names_round_trip() {
        for field in TagField::ALL {
            assert_eq!(field.as_str().parse::<TagField>().unwrap(), field);
            assert_eq!(field.to_string(), field.as_str());
            let json = serde_json::to_value(field).unwrap();
            assert_eq!(json.as_str(), Some(field.as_str()));
        }
        assert!(matches!(
            "nope".parse::<TagField>(),
            Err(TagError::UnknownField(_))
        ));
    }

    #[test]
    fn text_fields_take_any_non_empty_string_without_nul() {
        for field in [
            TagField::Title,
            TagField::Artist,
            TagField::Album,
            TagField::AlbumArtist,
            TagField::OriginalArtist,
            TagField::Composer,
            TagField::Remixer,
            TagField::Lyricist,
            TagField::Subtitle,
            TagField::Isrc,
            TagField::Genre,
            TagField::Label,
            TagField::Comment,
            TagField::Key,
        ] {
            assert_eq!(set(field, " Ünï = x ").unwrap(), " Ünï = x ");
            assert!(set(field, "").is_err(), "{field} empty");
            assert!(set(field, "a\0b").is_err(), "{field} NUL");
        }
    }

    #[test]
    fn year_is_1_to_9999() {
        assert_eq!(set(TagField::Year, "1").unwrap(), "0001");
        assert_eq!(set(TagField::Year, "0999").unwrap(), "0999");
        assert_eq!(set(TagField::Year, "1999").unwrap(), "1999");
        assert_eq!(set(TagField::Year, "9999").unwrap(), "9999");
        for bad in ["0", "10000", "-1", "19.9", "abc", "", "+5", " 5"] {
            assert!(set(TagField::Year, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn release_date_is_a_valid_calendar_date() {
        assert_eq!(
            set(TagField::ReleaseDate, "2024-02-29").unwrap(),
            "2024-02-29"
        );
        for bad in [
            "2023-02-29",
            "1900-02-29",
            "2024-13-01",
            "2024-00-10",
            "2024-04-31",
            "2024-1-01",
            "24-01-01",
            "2024/01/01",
            "2024-01-01T00:00",
            "",
            "0000-01-01",
        ] {
            assert!(set(TagField::ReleaseDate, bad).is_err(), "{bad}");
        }
        assert_eq!(
            set(TagField::ReleaseDate, "2000-02-29").unwrap(),
            "2000-02-29"
        );
    }

    #[test]
    fn track_and_disc_are_1_to_65535() {
        for field in [TagField::TrackNumber, TagField::DiscNumber] {
            assert_eq!(set(field, "1").unwrap(), "1");
            assert_eq!(set(field, "65535").unwrap(), "65535");
            assert_eq!(set(field, "007").unwrap(), "7");
            for bad in ["0", "65536", "3/12", "-1", "", "x"] {
                assert!(set(field, bad).is_err(), "{field} {bad}");
            }
        }
    }

    #[test]
    fn bpm_is_20_to_400_with_two_decimals_and_trimmed_zeros() {
        assert_eq!(set(TagField::Bpm, "128").unwrap(), "128");
        assert_eq!(set(TagField::Bpm, "128.00").unwrap(), "128");
        assert_eq!(set(TagField::Bpm, "127.50").unwrap(), "127.5");
        assert_eq!(set(TagField::Bpm, "127.5").unwrap(), "127.5");
        assert_eq!(set(TagField::Bpm, "127.05").unwrap(), "127.05");
        assert_eq!(set(TagField::Bpm, "20").unwrap(), "20");
        assert_eq!(set(TagField::Bpm, "400").unwrap(), "400");
        assert_eq!(set(TagField::Bpm, "400.00").unwrap(), "400");
        for bad in [
            "19.99", "400.01", "401", "0", "128.123", "-120", "12a", "", ".5", "1e2", "128.",
        ] {
            assert!(set(TagField::Bpm, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn set_and_clear_of_one_field_conflict() {
        let mut changes = TagChanges::new();
        changes.set(TagField::Genre, "House").unwrap();
        assert!(changes.clear(TagField::Genre).is_err());
        changes.clear(TagField::Label).unwrap();
        assert!(changes.set(TagField::Label, "x").is_err());
        // The rejected calls changed nothing.
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes.get(TagField::Genre),
            Some(&TagValue::Set("House".into()))
        );
        assert_eq!(changes.get(TagField::Label), Some(&TagValue::Clear));
        // A repeat of the same action is fine; a second set replaces.
        changes.clear(TagField::Label).unwrap();
        changes.set(TagField::Genre, "Techno").unwrap();
        assert_eq!(
            changes.get(TagField::Genre),
            Some(&TagValue::Set("Techno".into()))
        );
        assert_eq!(changes.len(), 2);
    }

    #[test]
    fn parse_set_splits_at_the_first_equals() {
        let mut changes = TagChanges::new();
        assert!(changes.is_empty());
        changes.parse_set("title=a=b").unwrap();
        assert_eq!(
            changes.get(TagField::Title),
            Some(&TagValue::Set("a=b".into()))
        );
        changes.parse_set("bpm=128.0").unwrap();
        assert_eq!(
            changes.get(TagField::Bpm),
            Some(&TagValue::Set("128".into()))
        );
        assert_eq!(changes.len(), 2);
        assert!(!changes.is_empty());
        let fields: Vec<_> = changes.iter().map(|(f, _)| f).collect();
        assert_eq!(fields, [TagField::Title, TagField::Bpm]);
    }

    #[test]
    fn require_non_empty_names_the_empty_case() {
        let mut changes = TagChanges::new();
        let err = changes.require_non_empty().unwrap_err();
        assert!(err.is_usage());
        assert!(matches!(&err, TagError::InvalidValue { field, .. } if field == "changes"));
        changes.clear(TagField::Label).unwrap();
        assert_eq!(changes.require_non_empty().unwrap().len(), 1);
    }

    #[test]
    fn parse_set_errors_are_usage_errors() {
        let mut changes = TagChanges::new();
        let unknown = changes.parse_set("nope=1").unwrap_err();
        assert!(matches!(unknown, TagError::UnknownField(_)));
        let missing = changes.parse_set("title").unwrap_err();
        assert!(matches!(missing, TagError::InvalidValue { .. }));
        let empty = changes.parse_set("title=").unwrap_err();
        assert!(matches!(empty, TagError::InvalidValue { .. }));
        for e in [unknown, missing, empty] {
            assert!(e.is_usage());
        }
        assert!(changes.is_empty());
        let conflict = {
            changes.clear(TagField::Title).unwrap();
            changes.parse_set("title=x").unwrap_err()
        };
        assert!(conflict.is_usage());
    }
}
