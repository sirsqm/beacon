//! Stable, typed identifiers for project entities.

use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! define_id {
    ($(#[$outer:meta])* $name:ident) => {
        $(#[$outer])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Creates a new random identifier.
            #[must_use]
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// Wraps an existing UUID.
            #[must_use]
            pub const fn from_uuid(value: Uuid) -> Self {
                Self(value)
            }

            /// Returns the underlying UUID.
            #[must_use]
            pub const fn as_uuid(&self) -> &Uuid {
                &self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }
    };
}

define_id! {
    /// Stable identifier for a media asset.
    AssetId
}

define_id! {
    /// Stable identifier for a clip on a timeline track.
    ClipId
}

define_id! {
    /// Stable identifier for a timeline track.
    TrackId
}

define_id! {
    /// Stable identifier for an effect instance attached to a clip.
    EffectId
}

define_id! {
    /// Stable identifier for a timeline marker.
    MarkerId
}

define_id! {
    /// Stable identifier for a transition between two adjacent clips.
    TransitionId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_display_as_uuid() {
        let first = ClipId::new();
        let second = ClipId::new();
        assert_ne!(first, second);
        assert_eq!(first.to_string(), first.as_uuid().to_string());
        assert_eq!(ClipId::from_uuid(*first.as_uuid()), first);
    }

    #[test]
    fn ids_round_trip_through_json() {
        let id = TrackId::new();
        let json = serde_json::to_string(&id).expect("serialize id");
        let decoded: TrackId = serde_json::from_str(&json).expect("deserialize id");
        assert_eq!(id, decoded);
    }
}
