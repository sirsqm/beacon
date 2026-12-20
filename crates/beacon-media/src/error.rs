//! Media errors.

use std::path::PathBuf;

use beacon_core::AssetId;
use thiserror::Error;

/// Errors produced by media operations.
#[derive(Debug, Error)]
pub enum MediaError {
    /// A filesystem operation failed.
    #[error("failed to access {path}: {source}")]
    Io {
        /// Path that could not be accessed.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// An asset with the same identifier is already in the library.
    #[error("media asset {0} is already in the library")]
    DuplicateAsset(AssetId),
    /// No asset with this identifier exists.
    #[error("media asset {0} was not found")]
    AssetNotFound(AssetId),
    /// A media asset must have a non-empty name.
    #[error("media asset name must not be empty")]
    InvalidName,
    /// Channel counts must be between 1 and 32.
    #[error("audio channel count {0} is outside the supported range 1..=32")]
    InvalidChannels(u16),
    /// A probing backend could not read the media.
    #[error("failed to probe media: {0}")]
    Probe(String),
    /// The external media backend is not available.
    #[error("media backend {binary} is not available: {source}")]
    BackendUnavailable {
        /// Binary or component that was not found.
        binary: String,
        /// Underlying process error.
        source: std::io::Error,
    },
    /// An external media tool returned a failure status.
    #[error("media tool {program} failed with status {status:?}: {stderr}")]
    ToolFailed {
        /// Tool that failed.
        program: String,
        /// Exit status code, when available.
        status: Option<i32>,
        /// Captured standard error.
        stderr: String,
    },
    /// The file contains no video stream.
    #[error("media has no video stream")]
    NoVideoStream,
    /// The file contains no audio stream.
    #[error("media has no audio stream")]
    NoAudioStream,
    /// The backend returned malformed or inconsistent data.
    #[error("invalid media data: {0}")]
    InvalidMedia(String),
    /// The backend does not implement sequential video decoding.
    #[error("the media backend does not support streaming video decode")]
    StreamingUnavailable,
    /// The background worker is no longer accepting jobs.
    #[error("media worker is closed")]
    WorkerClosed,
    /// The background worker queue is full.
    #[error("media worker queue is full")]
    WorkerBusy,
}
