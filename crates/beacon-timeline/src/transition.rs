//! Transition model.

use beacon_core::{ClipId, Frame, TimeRange, TransitionId};
use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::error::TimelineError;

/// Minimum duration of a transition, in frames.
pub const MIN_TRANSITION_FRAMES: u64 = 2;

/// The treatment applied between two adjacent clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    /// Cross-fade from the outgoing video clip into the incoming clip.
    #[default]
    CrossDissolve,
    /// Constant-power cross-fade between two audio clips.
    AudioCrossfade,
}

impl TransitionKind {
    /// Returns a human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CrossDissolve => "Cross dissolve",
            Self::AudioCrossfade => "Audio crossfade",
        }
    }

    /// Returns `true` when this transition applies to audio tracks.
    #[must_use]
    pub const fn is_audio(self) -> bool {
        matches!(self, Self::AudioCrossfade)
    }
}

/// A transition attached to the edit point between two adjacent clips.
///
/// The transition occupies the final frames of the outgoing clip. The incoming
/// clip's source is sampled before its in point for the same frames, so the
/// incoming clip needs source handles equal to the transition duration. This
/// keeps the timeline model gapless while still producing a true cross-fade.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    id: TransitionId,
    left_clip_id: ClipId,
    right_clip_id: ClipId,
    duration: Frame,
    #[serde(default)]
    kind: TransitionKind,
}

impl Transition {
    /// Creates a transition between two clips.
    pub fn new(
        left_clip_id: ClipId,
        right_clip_id: ClipId,
        duration: Frame,
        kind: TransitionKind,
    ) -> Result<Self, TimelineError> {
        if duration.get() < MIN_TRANSITION_FRAMES {
            return Err(TimelineError::TransitionTooShort(duration));
        }
        Ok(Self {
            id: TransitionId::new(),
            left_clip_id,
            right_clip_id,
            duration,
            kind,
        })
    }

    /// Returns the transition identifier.
    #[must_use]
    pub const fn id(&self) -> TransitionId {
        self.id
    }

    /// Returns the outgoing clip.
    #[must_use]
    pub const fn left_clip_id(&self) -> ClipId {
        self.left_clip_id
    }

    /// Returns the incoming clip.
    #[must_use]
    pub const fn right_clip_id(&self) -> ClipId {
        self.right_clip_id
    }

    /// Returns the transition duration in frames.
    #[must_use]
    pub const fn duration(&self) -> Frame {
        self.duration
    }

    /// Returns the transition kind.
    #[must_use]
    pub const fn kind(&self) -> TransitionKind {
        self.kind
    }

    /// Returns the half-open timeline range occupied by the transition.
    ///
    /// The range ends at the shared edit point. The incoming clip's source is
    /// sampled before its in point for every frame in this range.
    #[must_use]
    pub fn window(&self, left: &Clip, right: &Clip) -> Option<TimeRange> {
        if left.range().end() != right.range().start() {
            return None;
        }
        let end = left.range().end();
        let start = end.saturating_sub(self.duration);
        Some(TimeRange::new(start, self.duration))
    }

    /// Returns the incoming-clip alpha at a frame, where zero is fully
    /// transparent and one is fully opaque.
    #[must_use]
    pub fn progress(&self, left: &Clip, right: &Clip, frame: Frame) -> Option<f32> {
        let window = self.window(left, right)?;
        if !window.contains(frame) {
            return None;
        }
        if self.duration.get() <= 1 {
            return Some(1.0);
        }
        let offset = frame.saturating_sub(window.start()).get() as f32;
        Some(offset / (self.duration.get() - 1) as f32)
    }

    pub(crate) fn set_duration(&mut self, duration: Frame) -> Result<(), TimelineError> {
        if duration.get() < MIN_TRANSITION_FRAMES {
            return Err(TimelineError::TransitionTooShort(duration));
        }
        self.duration = duration;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::AssetId;

    fn clip(start: u64, duration: u64, source_start: u64) -> Clip {
        Clip::new(
            AssetId::new(),
            "clip",
            TimeRange::new(Frame::new(start), Frame::new(duration)),
            Frame::new(source_start),
        )
        .expect("clip")
    }

    #[test]
    fn transition_window_ends_at_the_edit_point() {
        let left = clip(0, 30, 0);
        let right = clip(30, 30, 20);
        let transition = Transition::new(
            left.id(),
            right.id(),
            Frame::new(10),
            TransitionKind::CrossDissolve,
        )
        .expect("transition");
        assert_eq!(
            transition.window(&left, &right),
            Some(TimeRange::new(Frame::new(20), Frame::new(10)))
        );
        assert_eq!(
            transition.progress(&left, &right, Frame::new(20)),
            Some(0.0)
        );
        assert_eq!(
            transition.progress(&left, &right, Frame::new(29)),
            Some(1.0)
        );
        assert_eq!(transition.progress(&left, &right, Frame::new(30)), None);
    }

    #[test]
    fn transitions_require_at_least_two_frames() {
        let left = ClipId::new();
        let right = ClipId::new();
        assert!(matches!(
            Transition::new(left, right, Frame::new(1), TransitionKind::CrossDissolve),
            Err(TimelineError::TransitionTooShort(_))
        ));
    }
}
