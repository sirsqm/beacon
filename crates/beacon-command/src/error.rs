//! Command errors.

use beacon_core::{AssetId, Frame};
use beacon_effects::EffectError;
use beacon_media::{MediaError, MediaKind};
use beacon_project::ProjectError;
use beacon_timeline::{TimelineError, TrackKind};
use thiserror::Error;

/// Errors produced while applying an editing command.
#[derive(Debug, Error)]
pub enum CommandError {
    /// Project-level validation or persistence failed.
    #[error(transparent)]
    Project(#[from] ProjectError),
    /// Timeline validation failed.
    #[error(transparent)]
    Timeline(#[from] TimelineError),
    /// Media library validation failed.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// Effect validation failed.
    #[error(transparent)]
    Effect(#[from] EffectError),
    /// A command referenced a missing media asset.
    #[error("media asset {0} was not found")]
    AssetNotFound(AssetId),
    /// A media asset is still referenced by one or more clips.
    #[error("media asset {0} is still used by the timeline")]
    AssetInUse(AssetId),
    /// A clip would read beyond the end of its source asset.
    #[error("clip requires source frames up to {requested}, but the asset ends at {available}")]
    SourceRangeExceeded {
        /// Exclusive source end frame requested.
        requested: Frame,
        /// Exclusive source end frame available.
        available: Frame,
    },
    /// A trim or slip would move before the start of its source asset.
    #[error("edit needs {shortfall} source frames before the start of the asset")]
    SourceRangeUnderflow {
        /// Number of source frames the edit would move before frame zero.
        shortfall: Frame,
    },
    /// A media asset cannot be placed on the destination track kind.
    #[error("cannot place {media:?} media on a {track:?} track")]
    IncompatibleTrack {
        /// Kind of media being placed.
        media: MediaKind,
        /// Destination track kind.
        track: TrackKind,
    },
    /// The command is structurally invalid.
    #[error("invalid command: {0}")]
    Invalid(String),
    /// A command inside a group failed after earlier commands had applied.
    #[error("command {index} in group failed: {source}")]
    GroupFailed {
        /// Zero-based index of the failing command.
        index: usize,
        /// Underlying command error.
        #[source]
        source: Box<CommandError>,
    },
}
