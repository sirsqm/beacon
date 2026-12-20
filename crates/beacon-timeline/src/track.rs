//! Track model.

use beacon_core::{ClipId, Frame, TimeRange, TrackId, TransitionId};
use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::error::TimelineError;
use crate::transition::Transition;

/// The role a track plays in playback and rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// A visual track composited into the preview or export.
    Video,
    /// An audio track mixed into the master output.
    Audio,
    /// A subtitle or caption track.
    Subtitle,
}

impl TrackKind {
    /// Returns a human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Subtitle => "Subtitle",
        }
    }

    /// Returns `true` for visual tracks.
    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Video | Self::Subtitle)
    }

    /// Returns `true` for audio tracks.
    #[must_use]
    pub const fn is_audio(self) -> bool {
        matches!(self, Self::Audio)
    }
}

/// A lane of clips sharing a kind and edit state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    id: TrackId,
    name: String,
    kind: TrackKind,
    pub(crate) clips: Vec<Clip>,
    #[serde(default)]
    pub(crate) transitions: Vec<Transition>,
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    solo: bool,
    #[serde(default)]
    locked: bool,
}

impl Track {
    /// Creates an empty track.
    pub fn new(name: impl Into<String>, kind: TrackKind) -> Result<Self, TimelineError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(TimelineError::EmptyTrackName);
        }
        Ok(Self {
            id: TrackId::new(),
            name,
            kind,
            clips: Vec::new(),
            transitions: Vec::new(),
            muted: false,
            solo: false,
            locked: false,
        })
    }

    /// Returns the track identifier.
    #[must_use]
    pub const fn id(&self) -> TrackId {
        self.id
    }

    /// Returns the display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the track kind.
    #[must_use]
    pub const fn kind(&self) -> TrackKind {
        self.kind
    }

    /// Returns the clips on the track in start-frame order.
    #[must_use]
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// Returns a clip by identifier.
    #[must_use]
    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.iter().find(|clip| clip.id() == id)
    }

    /// Returns the transitions on this track.
    #[must_use]
    pub fn transitions(&self) -> &[Transition] {
        &self.transitions
    }

    /// Returns a transition by identifier.
    #[must_use]
    pub fn transition(&self, id: TransitionId) -> Option<&Transition> {
        self.transitions
            .iter()
            .find(|transition| transition.id() == id)
    }

    /// Returns the transition between two adjacent clips.
    #[must_use]
    pub fn transition_between(&self, left: ClipId, right: ClipId) -> Option<&Transition> {
        self.transitions.iter().find(|transition| {
            transition.left_clip_id() == left && transition.right_clip_id() == right
        })
    }

    /// Returns the clips referenced by a transition.
    #[must_use]
    pub fn transition_clips(&self, transition: &Transition) -> Option<(&Clip, &Clip)> {
        Some((
            self.clip(transition.left_clip_id())?,
            self.clip(transition.right_clip_id())?,
        ))
    }

    /// Returns the transitions whose window contains a frame.
    pub fn transitions_at(&self, frame: Frame) -> impl Iterator<Item = &Transition> {
        self.transitions.iter().filter(move |transition| {
            self.transition_clips(transition)
                .and_then(|(left, right)| transition.window(left, right))
                .is_some_and(|window| window.contains(frame))
        })
    }

    /// Returns whether the track is muted.
    #[must_use]
    pub const fn muted(&self) -> bool {
        self.muted
    }

    /// Returns whether the track is soloed.
    #[must_use]
    pub const fn solo(&self) -> bool {
        self.solo
    }

    /// Returns whether the track is locked against edits.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.locked
    }

    /// Returns the exclusive end frame of the last clip.
    #[must_use]
    pub fn duration(&self) -> Frame {
        self.clips
            .iter()
            .map(|clip| clip.range().end())
            .max()
            .unwrap_or(Frame::ZERO)
    }

    /// Returns clips active at a frame.
    pub fn clips_at(&self, frame: Frame) -> impl Iterator<Item = &Clip> {
        self.clips
            .iter()
            .filter(move |clip| clip.range().contains(frame))
    }

    /// Renames the track.
    pub fn set_name(&mut self, name: impl Into<String>) -> Result<(), TimelineError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(TimelineError::EmptyTrackName);
        }
        self.name = name;
        Ok(())
    }

    /// Mutes or unmutes the track.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Solos or unsolos the track.
    pub fn set_solo(&mut self, solo: bool) {
        self.solo = solo;
    }

    /// Locks or unlocks the track.
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    pub(crate) fn add_clip(&mut self, clip: Clip) -> Result<(), TimelineError> {
        if let Some(existing) = self
            .clips
            .iter()
            .find(|existing| existing.range().overlaps(clip.range()))
        {
            return Err(TimelineError::Overlap {
                existing: existing.id(),
                track: self.id,
            });
        }
        self.clips.push(clip);
        self.sort_clips();
        Ok(())
    }

    pub(crate) fn remove_clip(&mut self, id: ClipId) -> Result<Clip, TimelineError> {
        let index = self.clip_index(id)?;
        let clip = self.clips.remove(index);
        self.transitions.retain(|transition| {
            transition.left_clip_id() != id && transition.right_clip_id() != id
        });
        Ok(clip)
    }

    pub(crate) fn add_transition(&mut self, transition: Transition) {
        self.transitions.push(transition);
    }

    pub(crate) fn remove_transition(
        &mut self,
        id: TransitionId,
    ) -> Result<Transition, TimelineError> {
        let index = self.transition_index(id)?;
        Ok(self.transitions.remove(index))
    }

    pub(crate) fn transition_mut(
        &mut self,
        id: TransitionId,
    ) -> Result<&mut Transition, TimelineError> {
        let index = self.transition_index(id)?;
        Ok(&mut self.transitions[index])
    }

    pub(crate) fn transition_index(&self, id: TransitionId) -> Result<usize, TimelineError> {
        self.transitions
            .iter()
            .position(|transition| transition.id() == id)
            .ok_or(TimelineError::TransitionNotFound(id))
    }

    pub(crate) fn clip_mut(&mut self, id: ClipId) -> Result<&mut Clip, TimelineError> {
        let index = self.clip_index(id)?;
        Ok(&mut self.clips[index])
    }

    pub(crate) fn clip_index(&self, id: ClipId) -> Result<usize, TimelineError> {
        self.clips
            .iter()
            .position(|clip| clip.id() == id)
            .ok_or(TimelineError::ClipNotFound(id))
    }

    pub(crate) fn sort_clips(&mut self) {
        self.clips.sort_by_key(|clip| clip.range().start());
    }

    pub(crate) fn clip_range_conflicts(
        &self,
        range: TimeRange,
        exclude: Option<ClipId>,
    ) -> Option<ClipId> {
        self.clips
            .iter()
            .filter(|clip| Some(clip.id()) != exclude)
            .find(|clip| clip.range().overlaps(range))
            .map(Clip::id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::AssetId;

    fn clip(start: u64, duration: u64) -> Clip {
        Clip::new(
            AssetId::new(),
            "clip",
            TimeRange::new(Frame::new(start), Frame::new(duration)),
            Frame::ZERO,
        )
        .expect("valid clip")
    }

    #[test]
    fn clips_are_sorted_and_duration_tracks_end() {
        let mut track = Track::new("Video 1", TrackKind::Video).expect("track");
        track.add_clip(clip(20, 10)).expect("add late clip");
        track.add_clip(clip(0, 5)).expect("add early clip");
        assert_eq!(track.duration(), Frame::new(30));
        assert_eq!(track.clips()[0].range().start(), Frame::ZERO);
    }

    #[test]
    fn overlapping_clips_are_rejected() {
        let mut track = Track::new("Video 1", TrackKind::Video).expect("track");
        track.add_clip(clip(0, 10)).expect("add clip");
        let error = track.add_clip(clip(5, 10)).expect_err("overlap");
        assert!(matches!(error, TimelineError::Overlap { .. }));
    }

    #[test]
    fn tracks_default_to_unmuted_unsoloed_and_unlocked() {
        let mut track = Track::new("Video 1", TrackKind::Video).expect("track");
        assert!(!track.muted());
        assert!(!track.solo());
        assert!(!track.locked());
        track.set_solo(true);
        assert!(track.solo());
        track.set_solo(false);
        assert!(!track.solo());
    }

    #[test]
    fn empty_track_names_are_rejected() {
        assert!(matches!(
            Track::new("  ", TrackKind::Audio),
            Err(TimelineError::EmptyTrackName)
        ));
    }
}
