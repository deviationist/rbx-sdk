//! Errors, and the plain description of one that goes into the JSON.

use serde::{Deserialize, Serialize};

/// What kind of failure a file or a call ended in. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorKind {
    /// The file does not exist.
    NotFound,
    /// The file exists but cannot be read.
    Unreadable,
    /// The file is not audio this SDK can decode.
    Unsupported,
    /// The options were rejected.
    InvalidOptions,
    /// The call was understood and declined on purpose: a write the SDK
    /// refuses rather than risk a file, or the installed library.
    Refused,
    /// A bug or an upstream failure.
    Internal,
}

impl ErrorKind {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Unreadable => "unreadable",
            Self::Unsupported => "unsupported",
            Self::InvalidOptions => "invalid_options",
            Self::Refused => "refused",
            Self::Internal => "internal",
        }
    }
}

impl std::fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A failure as it appears in the JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ErrorInfo {
    pub kind: ErrorKind,
    pub message: String,
}

/// Every way a call into the SDK can fail.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnalyzeError {
    #[error("invalid options: {0}")]
    InvalidOptions(String),
    #[error("unknown step `{0}`")]
    UnknownStep(String),
    #[error("step `{step}` is not available: {reason}")]
    UnavailableStep { step: String, reason: String },
    #[error("{message}")]
    Decode { kind: ErrorKind, message: String },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

impl AnalyzeError {
    /// The error as the JSON carries it.
    #[must_use]
    pub fn info(&self) -> ErrorInfo {
        let kind = match self {
            Self::InvalidOptions(_) | Self::UnknownStep(_) | Self::UnavailableStep { .. } => {
                ErrorKind::InvalidOptions
            }
            Self::Decode { kind, .. } => *kind,
            Self::Io(e) if e.kind() == std::io::ErrorKind::NotFound => ErrorKind::NotFound,
            Self::Io(_) => ErrorKind::Unreadable,
            Self::Internal(_) => ErrorKind::Internal,
        };
        ErrorInfo {
            kind,
            message: self.to_string(),
        }
    }

    /// True when the request itself was wrong (options, steps), as opposed
    /// to a file that could not be analysed. A head maps this to its usage
    /// exit code without matching variants; it follows [`Self::info`], so a
    /// variant added later answers consistently.
    #[must_use]
    pub fn is_usage(&self) -> bool {
        self.info().kind == ErrorKind::InvalidOptions
    }
}

/// The error kind an I/O error is reported as: phase 1's rule, shared by every
/// surface.
#[cfg(feature = "rekordbox")]
fn io_kind(e: &std::io::Error) -> ErrorKind {
    if e.kind() == std::io::ErrorKind::NotFound {
        ErrorKind::NotFound
    } else {
        ErrorKind::Unreadable
    }
}

/// Every way a tag call can fail (feature `rekordbox`).
#[cfg(feature = "rekordbox")]
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TagError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("unreadable: {0}")]
    Unreadable(String),
    #[error("unknown field `{0}`")]
    UnknownField(String),
    #[error("invalid value for {field}: {message}")]
    InvalidValue {
        /// The field's name, or the spec that named none.
        field: String,
        message: String,
    },
    #[error("refused ({reason}): {message}")]
    Refused {
        reason: crate::tags::RefusalReason,
        message: String,
    },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

#[cfg(feature = "rekordbox")]
impl TagError {
    /// The error as the JSON carries it.
    #[must_use]
    pub fn info(&self) -> ErrorInfo {
        let kind = match self {
            Self::NotFound(_) => ErrorKind::NotFound,
            Self::Unsupported(_) => ErrorKind::Unsupported,
            Self::Unreadable(_) => ErrorKind::Unreadable,
            Self::UnknownField(_) | Self::InvalidValue { .. } => ErrorKind::InvalidOptions,
            Self::Refused { .. } => ErrorKind::Refused,
            Self::Io(e) => io_kind(e),
            Self::Internal(_) => ErrorKind::Internal,
        };
        ErrorInfo {
            kind,
            message: self.to_string(),
        }
    }

    /// True when the request itself was wrong; follows [`Self::info`].
    #[must_use]
    pub fn is_usage(&self) -> bool {
        self.info().kind == ErrorKind::InvalidOptions
    }
}

/// Every way a library call can fail (feature `rekordbox`).
#[cfg(feature = "rekordbox")]
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LibraryError {
    #[error("not found: {0}")]
    NotFound(String),
    /// Not a library, a wrong passphrase, or a load error; the upstream error
    /// as text.
    #[error("unreadable: {0}")]
    Unreadable(String),
    #[error("{0}")]
    InstalledLibrary(String),
    #[error("no track with id `{0}`")]
    UnknownTrack(String),
    #[error("no playlist with id `{0}`")]
    UnknownPlaylist(String),
    #[error("invalid options: {0}")]
    InvalidOptions(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

#[cfg(feature = "rekordbox")]
impl LibraryError {
    /// The error as the JSON carries it.
    #[must_use]
    pub fn info(&self) -> ErrorInfo {
        let kind = match self {
            Self::NotFound(_) | Self::UnknownTrack(_) | Self::UnknownPlaylist(_) => {
                ErrorKind::NotFound
            }
            Self::Unreadable(_) => ErrorKind::Unreadable,
            Self::InstalledLibrary(_) => ErrorKind::Refused,
            Self::InvalidOptions(_) => ErrorKind::InvalidOptions,
            Self::Io(e) => io_kind(e),
            Self::Internal(_) => ErrorKind::Internal,
        };
        ErrorInfo {
            kind,
            message: self.to_string(),
        }
    }

    /// True when the request itself was wrong; follows [`Self::info`].
    #[must_use]
    pub fn is_usage(&self) -> bool {
        self.info().kind == ErrorKind::InvalidOptions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_serialises_as_refused() {
        let json = serde_json::to_value(ErrorKind::Refused).unwrap();
        assert_eq!(json.as_str(), Some("refused"));
    }

    #[cfg(feature = "rekordbox")]
    #[test]
    fn tag_error_info_and_usage() {
        use crate::tags::RefusalReason;
        let io = |k: std::io::ErrorKind| TagError::Io(k.into());
        let cases: Vec<(TagError, ErrorKind, bool)> = vec![
            (TagError::NotFound("x".into()), ErrorKind::NotFound, false),
            (
                TagError::Unsupported("x".into()),
                ErrorKind::Unsupported,
                false,
            ),
            (
                TagError::Unreadable("x".into()),
                ErrorKind::Unreadable,
                false,
            ),
            (
                TagError::UnknownField("x".into()),
                ErrorKind::InvalidOptions,
                true,
            ),
            (
                TagError::InvalidValue {
                    field: "year".into(),
                    message: "m".into(),
                },
                ErrorKind::InvalidOptions,
                true,
            ),
            (
                TagError::Refused {
                    reason: RefusalReason::ReadOnly,
                    message: "m".into(),
                },
                ErrorKind::Refused,
                false,
            ),
            (io(std::io::ErrorKind::NotFound), ErrorKind::NotFound, false),
            (
                io(std::io::ErrorKind::PermissionDenied),
                ErrorKind::Unreadable,
                false,
            ),
            (TagError::Internal("x".into()), ErrorKind::Internal, false),
        ];
        for (error, kind, usage) in cases {
            assert_eq!(error.info().kind, kind, "{error}");
            assert_eq!(error.is_usage(), usage, "{error}");
        }
    }

    #[cfg(feature = "rekordbox")]
    #[test]
    fn library_error_info_and_usage() {
        let io = |k: std::io::ErrorKind| LibraryError::Io(k.into());
        let cases: Vec<(LibraryError, ErrorKind, bool)> = vec![
            (
                LibraryError::NotFound("x".into()),
                ErrorKind::NotFound,
                false,
            ),
            (
                LibraryError::Unreadable("x".into()),
                ErrorKind::Unreadable,
                false,
            ),
            (
                LibraryError::InstalledLibrary("x".into()),
                ErrorKind::Refused,
                false,
            ),
            (
                LibraryError::UnknownTrack("1".into()),
                ErrorKind::NotFound,
                false,
            ),
            (
                LibraryError::UnknownPlaylist("1".into()),
                ErrorKind::NotFound,
                false,
            ),
            (
                LibraryError::InvalidOptions("x".into()),
                ErrorKind::InvalidOptions,
                true,
            ),
            (io(std::io::ErrorKind::NotFound), ErrorKind::NotFound, false),
            (
                io(std::io::ErrorKind::PermissionDenied),
                ErrorKind::Unreadable,
                false,
            ),
            (
                LibraryError::Internal("x".into()),
                ErrorKind::Internal,
                false,
            ),
        ];
        for (error, kind, usage) in cases {
            assert_eq!(error.info().kind, kind, "{error}");
            assert_eq!(error.is_usage(), usage, "{error}");
        }
    }

    #[test]
    fn display_matches_the_json_name() {
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::Unreadable,
            ErrorKind::Unsupported,
            ErrorKind::InvalidOptions,
            ErrorKind::Refused,
            ErrorKind::Internal,
        ] {
            let json = serde_json::to_value(kind).unwrap();
            assert_eq!(json.as_str(), Some(kind.to_string().as_str()));
        }
    }

    #[test]
    fn usage_errors_are_the_request_not_the_file() {
        assert!(AnalyzeError::InvalidOptions("x".into()).is_usage());
        assert!(AnalyzeError::UnknownStep("x".into()).is_usage());
        assert!(AnalyzeError::UnavailableStep {
            step: "phrase".into(),
            reason: "stub".into()
        }
        .is_usage());
        assert!(!AnalyzeError::Io(std::io::Error::from(std::io::ErrorKind::NotFound)).is_usage());
        assert!(!AnalyzeError::Decode {
            kind: ErrorKind::Unsupported,
            message: "x".into()
        }
        .is_usage());
        assert!(!AnalyzeError::Internal("x".into()).is_usage());
    }

    #[test]
    fn info_maps_each_variant() {
        let k = |e: AnalyzeError| e.info().kind;
        assert_eq!(
            k(AnalyzeError::InvalidOptions("x".into())),
            ErrorKind::InvalidOptions
        );
        assert_eq!(
            k(AnalyzeError::UnknownStep("x".into())),
            ErrorKind::InvalidOptions
        );
        assert_eq!(
            k(AnalyzeError::UnavailableStep {
                step: "x".into(),
                reason: "y".into()
            }),
            ErrorKind::InvalidOptions
        );
        assert_eq!(
            k(AnalyzeError::Decode {
                kind: ErrorKind::Unsupported,
                message: "m".into()
            }),
            ErrorKind::Unsupported
        );
        assert_eq!(
            k(AnalyzeError::Io(std::io::ErrorKind::NotFound.into())),
            ErrorKind::NotFound
        );
        assert_eq!(
            k(AnalyzeError::Io(
                std::io::ErrorKind::PermissionDenied.into()
            )),
            ErrorKind::Unreadable
        );
        assert_eq!(k(AnalyzeError::Internal("x".into())), ErrorKind::Internal);
    }
}
