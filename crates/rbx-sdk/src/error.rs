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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_matches_the_json_name() {
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::Unreadable,
            ErrorKind::Unsupported,
            ErrorKind::InvalidOptions,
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
