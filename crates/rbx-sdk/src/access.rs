//! The access mode every write call states.

/// Whether a call may write. Read-only is the default.
///
/// `ReadOnly` refuses every write call, dry runs included, before it stats,
/// opens, copies or sweeps anything. `ReadWrite` is the caller's explicit,
/// per-call permission; the cargo feature `write` must also be on for any
/// write function to exist. See `docs/access.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessMode {
    /// Refuse every write.
    #[default]
    ReadOnly,
    /// The caller allows this call to write.
    ReadWrite,
}
