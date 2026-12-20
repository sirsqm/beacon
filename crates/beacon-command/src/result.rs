//! Structured command results.

use beacon_core::{AssetId, ClipId, EffectId, MarkerId, TrackId, TransitionId};
use serde::{Deserialize, Serialize};

/// A reference to an entity affected by a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum EntityRef {
    /// The project document itself.
    Project,
    /// A timeline track.
    Track(TrackId),
    /// A timeline clip.
    Clip(ClipId),
    /// A media asset.
    Asset(AssetId),
    /// An effect instance.
    Effect(EffectId),
    /// A timeline marker.
    Marker(MarkerId),
    /// A transition between two clips.
    Transition(TransitionId),
}

/// A machine-readable summary of a successful command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandResult {
    /// Human-readable summary suitable for a status bar or tool response.
    pub summary: String,
    /// Entities created by the command.
    pub created: Vec<EntityRef>,
    /// Entities removed by the command.
    pub removed: Vec<EntityRef>,
}

impl CommandResult {
    /// Creates an empty result with a summary.
    #[must_use]
    pub fn new(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
            created: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// Adds a created entity.
    #[must_use]
    pub fn created(mut self, entity: EntityRef) -> Self {
        self.created.push(entity);
        self
    }

    /// Adds a removed entity.
    #[must_use]
    pub fn removed(mut self, entity: EntityRef) -> Self {
        self.removed.push(entity);
        self
    }
}
