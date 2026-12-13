//! Command errors.

use beacon_core::{AssetId, Frame};
use beacon_effects::EffectError;
use beacon_media::MediaError;
use beacon_project::ProjectError;
use beacon_timeline::TimelineError;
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
    /// The command is structurally invalid.
    #[error("invalid command: {0}")]
    Invalid(String),
}
