//! What can go wrong while loading the content pack.

use thiserror::Error;

/// A content pack that cannot be used as-is.
///
/// Every variant names the document it came from, because the pack is authored by
/// hand and the message is the whole diagnostic a content author gets: a bare
/// `serde` error without a file path is not actionable.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ContentError {
    /// The pack directory could not be read.
    #[error("content: cannot read {path}: {reason}")]
    Io {
        /// Path that failed, relative to the pack root.
        path: String,
        /// Operating-system message.
        reason: String,
    },

    /// A document is not valid JSON for its declared shape.
    #[error("content: {path} is invalid: {reason}")]
    Parse {
        /// Path that failed, relative to the pack root.
        path: String,
        /// Parser message, including line and column.
        reason: String,
    },

    /// A document's `dataset_version` disagrees with the manifest.
    #[error("content: {path} declares dataset_version {found}, manifest says {expected}")]
    DatasetVersionMismatch {
        /// Path of the offending document.
        path: String,
        /// Version the manifest declares.
        expected: u32,
        /// Version the document declares.
        found: u32,
    },

    /// A file listed in the manifest is missing from disk.
    #[error("content: {path} is listed in the manifest but missing from disk")]
    MissingFile {
        /// Path listed in the manifest.
        path: String,
    },

    /// The pack declares a dataset version of zero, which no world may reference.
    #[error("content: dataset_version 0 is not a valid pack version")]
    ZeroDatasetVersion,

    /// A document the pack is required to carry is absent from the manifest.
    #[error("content: the manifest does not list {path}")]
    UnlistedDocument {
        /// Document the loader needs.
        path: String,
    },

    /// A document parses but its tables do not line up.
    ///
    /// This is the interesting class of failure: the JSON is well formed and every
    /// field is known, but a matrix has the wrong number of columns for the code
    /// list it is indexed by. Reading it would silently use the wrong column, so the
    /// pack is rejected instead.
    #[error("content: {path} is structurally inconsistent: {reason}")]
    Structure {
        /// Path of the offending document.
        path: String,
        /// What does not line up.
        reason: String,
    },
}
impl ContentError {
    /// The document inside the pack this error is about.
    ///
    /// Variants that concern the pack as a whole report the manifest, because that
    /// is the file an author has to fix.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Io { path, .. }
            | Self::Parse { path, .. }
            | Self::DatasetVersionMismatch { path, .. }
            | Self::MissingFile { path }
            | Self::UnlistedDocument { path }
            | Self::Structure { path, .. } => path,
            Self::ZeroDatasetVersion => "manifest.json",
        }
    }
}
