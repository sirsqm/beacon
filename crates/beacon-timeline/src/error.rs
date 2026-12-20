//! Timeline errors.

use beacon_core::{ClipId, EffectId, Frame, MarkerId, TrackId, TransitionId};
use thiserror::Error;

use crate::transition::TransitionKind;

/// Errors produced by timeline edits and validation.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TimelineError {
    /// No track with this identifier exists.
    #[error("track {0} was not found")]
    TrackNotFound(TrackId),
    /// No clip with this identifier exists.
    #[error("clip {0} was not found")]
    ClipNotFound(ClipId),
    /// A track identifier is already in use.
    #[error("track {0} already exists")]
    DuplicateTrackId(TrackId),
    /// A clip identifier is already in use.
    #[error("clip {0} already exists")]
    DuplicateClipId(ClipId),
    /// The track is locked against edits.
    #[error("track {0} is locked")]
    TrackLocked(TrackId),
    /// A track index is outside the current track list.
    #[error("track index {index} is out of bounds for {tracks} tracks")]
    TrackIndexOutOfBounds {
        /// Requested index.
        index: usize,
        /// Current number of tracks.
        tracks: usize,
    },
    /// A track name must not be empty.
    #[error("track name must not be empty")]
    EmptyTrackName,
    /// A clip name must not be empty.
    #[error("clip name must not be empty")]
    EmptyClipName,
    /// Clips must occupy at least one frame.
    #[error("clip duration must be greater than zero")]
    EmptyClip,
    /// A clip overlaps an existing clip on the same track.
    #[error("clip overlaps existing clip {existing} on track {track}")]
    Overlap {
        /// Existing clip that would be overlapped.
        existing: ClipId,
        /// Track containing both clips.
        track: TrackId,
    },
    /// A split point must lie strictly inside a clip.
    #[error("cannot split clip at frame {at}; clip spans {start}..{end}")]
    InvalidSplit {
        /// Requested split frame.
        at: Frame,
        /// Clip start.
        start: Frame,
        /// Clip end.
        end: Frame,
    },
    /// Trimming would move the source range before its start.
    #[error("trim would require {requested} source frames but only {available} are available")]
    TrimOutOfSource {
        /// Frames required before the current source start.
        requested: Frame,
        /// Frames available before the current source start.
        available: Frame,
    },
    /// A roll edit requires two clips that share an edit point.
    #[error("clips {left} and {right} are not adjacent")]
    ClipsNotAdjacent {
        /// Left clip.
        left: ClipId,
        /// Right clip.
        right: ClipId,
    },
    /// A slide edit requires an adjacent clip on both sides.
    #[error("clip {0} needs adjacent clips on both sides for a slide edit")]
    SlideNeedsNeighbors(ClipId),
    /// No transition with this identifier exists on the track.
    #[error("transition {0} was not found")]
    TransitionNotFound(TransitionId),
    /// A transition already exists between this clip pair.
    #[error("a transition already exists between clips {left} and {right}")]
    DuplicateTransition {
        /// Left clip.
        left: ClipId,
        /// Right clip.
        right: ClipId,
    },
    /// A transition with the same identifier appears more than once.
    #[error("transition {0} is duplicated")]
    DuplicateTransitionId(TransitionId),
    /// Transitions must span at least two frames.
    #[error("transition duration must be at least two frames, got {0}")]
    TransitionTooShort(Frame),
    /// A transition is longer than the outgoing clip.
    #[error("transition duration {duration} exceeds the outgoing clip duration {available}")]
    TransitionTooLong {
        /// Requested duration.
        duration: Frame,
        /// Available frames in the outgoing clip.
        available: Frame,
    },
    /// The incoming clip has too few source frames before its in point.
    #[error(
        "transition needs {required} source frames before the incoming clip, but only {available} are available"
    )]
    InsufficientTransitionHandles {
        /// Required source frames.
        required: Frame,
        /// Available source frames before the incoming clip.
        available: Frame,
    },
    /// Transition windows overlap on the same track.
    #[error("transition window overlaps existing transition {existing}")]
    TransitionOverlap {
        /// Existing transition.
        existing: TransitionId,
    },
    /// Transitions are supported only on video and audio tracks.
    #[error("track {0} does not support transitions")]
    TransitionUnsupportedTrack(TrackId),
    /// The transition kind does not match the track kind.
    #[error("transition kind {kind:?} is not valid on track {track}")]
    TransitionKindMismatch {
        /// Track that rejected the transition.
        track: TrackId,
        /// Requested transition kind.
        kind: TransitionKind,
    },
    /// A roll edit point must lie strictly inside the adjacent pair.
    #[error("roll point {at} must lie inside {start}..{end}")]
    InvalidRoll {
        /// Requested edit point.
        at: Frame,
        /// Start of the left clip.
        start: Frame,
        /// End of the right clip.
        end: Frame,
    },
    /// No effect with this identifier exists on the clip.
    #[error("effect {0} was not found")]
    EffectNotFound(EffectId),
    /// An effect identifier is already used on the clip.
    #[error("effect {0} already exists on the clip")]
    DuplicateEffect(EffectId),
    /// An effect parameter key must not be empty.
    #[error("effect parameter key must not be empty")]
    EmptyParameterKey,
    /// No marker with this identifier exists.
    #[error("marker {0} was not found")]
    MarkerNotFound(MarkerId),
    /// A marker identifier is already in use.
    #[error("marker {0} already exists")]
    DuplicateMarkerId(MarkerId),
    /// A marker already occupies this frame.
    #[error("a marker already exists at frame {0}")]
    DuplicateMarkerFrame(Frame),
    /// Markers must be stored in frame order.
    #[error("marker at frame {current} follows marker at frame {previous}")]
    UnsortedMarkers {
        /// Previous marker frame.
        previous: Frame,
        /// Out-of-order marker frame.
        current: Frame,
    },
    /// A marker name must not be empty.
    #[error("marker name must not be empty")]
    EmptyMarkerName,
    /// The in point must precede the out point.
    #[error("in point {in_point} must precede out point {out_point}")]
    InvalidInOut {
        /// In point frame.
        in_point: Frame,
        /// Out point frame.
        out_point: Frame,
    },
    /// An edit range must contain at least one frame.
    #[error("edit range must contain at least one frame")]
    EmptyRange,
}
