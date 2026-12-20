//! Timeline container and editing operations.

use std::collections::HashSet;

use beacon_core::{ClipId, EffectId, Frame, MarkerId, TimeRange, TrackId, TransitionId};
use beacon_effects::{EffectInstance, ParameterValue};
use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::error::TimelineError;
use crate::marker::{Marker, MarkerColor};
use crate::track::{Track, TrackKind};
use crate::transition::{MIN_TRANSITION_FRAMES, Transition, TransitionKind};

/// An ordered collection of tracks and timeline markers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    tracks: Vec<Track>,
    #[serde(default)]
    markers: Vec<Marker>,
    #[serde(default)]
    in_point: Option<Frame>,
    #[serde(default)]
    out_point: Option<Frame>,
}

impl Timeline {
    /// Creates an empty timeline.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the tracks in composite order (bottom to top).
    #[must_use]
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Returns a track by identifier.
    #[must_use]
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|track| track.id() == id)
    }

    /// Returns a clip and its track by clip identifier.
    #[must_use]
    pub fn find_clip(&self, id: ClipId) -> Option<(&Track, &Clip)> {
        self.tracks
            .iter()
            .find_map(|track| track.clip(id).map(|clip| (track, clip)))
    }

    /// Returns a clip by track and clip identifier.
    #[must_use]
    pub fn clip(&self, track_id: TrackId, clip_id: ClipId) -> Option<&Clip> {
        self.track(track_id)?.clip(clip_id)
    }

    /// Adds a track and returns its identifier.
    pub fn add_track(
        &mut self,
        name: impl Into<String>,
        kind: TrackKind,
    ) -> Result<TrackId, TimelineError> {
        let track = Track::new(name, kind)?;
        let id = track.id();
        self.tracks.push(track);
        Ok(id)
    }

    /// Removes a track and all of its clips.
    pub fn remove_track(&mut self, id: TrackId) -> Result<Track, TimelineError> {
        let index = self.track_index(id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(id));
        }
        Ok(self.tracks.remove(index))
    }

    /// Moves a track to a new position in composite order.
    pub fn move_track(&mut self, id: TrackId, new_index: usize) -> Result<(), TimelineError> {
        let index = self.track_index(id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(id));
        }
        if new_index >= self.tracks.len() {
            return Err(TimelineError::TrackIndexOutOfBounds {
                index: new_index,
                tracks: self.tracks.len(),
            });
        }
        if index != new_index {
            let track = self.tracks.remove(index);
            self.tracks.insert(new_index, track);
        }
        Ok(())
    }

    /// Renames a track.
    pub fn rename_track(
        &mut self,
        id: TrackId,
        name: impl Into<String>,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(id)?;
        track.set_name(name)
    }

    /// Mutes or unmutes a track.
    pub fn set_track_muted(&mut self, id: TrackId, muted: bool) -> Result<(), TimelineError> {
        self.track_mut(id)?.set_muted(muted);
        Ok(())
    }

    /// Solos or unsolos a track.
    pub fn set_track_solo(&mut self, id: TrackId, solo: bool) -> Result<(), TimelineError> {
        self.track_mut(id)?.set_solo(solo);
        Ok(())
    }

    /// Locks or unlocks a track.
    pub fn set_track_locked(&mut self, id: TrackId, locked: bool) -> Result<(), TimelineError> {
        self.track_mut(id)?.set_locked(locked);
        Ok(())
    }

    /// Returns timeline markers in frame order.
    #[must_use]
    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    /// Returns a marker by identifier.
    #[must_use]
    pub fn marker(&self, id: MarkerId) -> Option<&Marker> {
        self.markers.iter().find(|marker| marker.id() == id)
    }

    /// Adds a marker.
    pub fn add_marker(&mut self, marker: Marker) -> Result<MarkerId, TimelineError> {
        if self.marker(marker.id()).is_some() {
            return Err(TimelineError::DuplicateMarkerId(marker.id()));
        }
        if self
            .markers
            .iter()
            .any(|existing| existing.frame() == marker.frame())
        {
            return Err(TimelineError::DuplicateMarkerFrame(marker.frame()));
        }
        let id = marker.id();
        self.markers.push(marker);
        self.sort_markers();
        Ok(id)
    }

    /// Removes a marker.
    pub fn remove_marker(&mut self, id: MarkerId) -> Result<Marker, TimelineError> {
        let index = self.marker_index(id)?;
        Ok(self.markers.remove(index))
    }

    /// Moves a marker to another frame.
    pub fn move_marker(&mut self, id: MarkerId, frame: Frame) -> Result<(), TimelineError> {
        if self
            .markers
            .iter()
            .any(|marker| marker.id() != id && marker.frame() == frame)
        {
            return Err(TimelineError::DuplicateMarkerFrame(frame));
        }
        self.marker_mut(id)?.set_frame(frame);
        self.sort_markers();
        Ok(())
    }

    /// Renames a marker.
    pub fn rename_marker(
        &mut self,
        id: MarkerId,
        name: impl Into<String>,
    ) -> Result<(), TimelineError> {
        self.marker_mut(id)?.set_name(name)
    }

    /// Sets a marker colour.
    pub fn set_marker_color(
        &mut self,
        id: MarkerId,
        color: MarkerColor,
    ) -> Result<(), TimelineError> {
        self.marker_mut(id)?.set_color(color);
        Ok(())
    }

    /// Returns the timeline in point.
    #[must_use]
    pub const fn in_point(&self) -> Option<Frame> {
        self.in_point
    }

    /// Returns the timeline out point.
    #[must_use]
    pub const fn out_point(&self) -> Option<Frame> {
        self.out_point
    }

    /// Returns the active work range when both in and out points are set.
    #[must_use]
    pub fn work_range(&self) -> Option<TimeRange> {
        match (self.in_point, self.out_point) {
            (Some(start), Some(end)) if end > start => Some(TimeRange::new(
                start,
                Frame::new(end.get().saturating_sub(start.get())),
            )),
            _ => None,
        }
    }

    /// Sets the in point. The in point must precede an existing out point.
    pub fn set_in_point(&mut self, frame: Frame) -> Result<(), TimelineError> {
        if let Some(out_point) = self.out_point
            && frame >= out_point
        {
            return Err(TimelineError::InvalidInOut {
                in_point: frame,
                out_point,
            });
        }
        self.in_point = Some(frame);
        Ok(())
    }

    /// Sets the out point. The out point must follow an existing in point.
    pub fn set_out_point(&mut self, frame: Frame) -> Result<(), TimelineError> {
        if let Some(in_point) = self.in_point
            && frame <= in_point
        {
            return Err(TimelineError::InvalidInOut {
                in_point,
                out_point: frame,
            });
        }
        self.out_point = Some(frame);
        Ok(())
    }

    /// Clears both the in and out points.
    pub fn clear_in_out(&mut self) {
        self.in_point = None;
        self.out_point = None;
    }

    /// Adds a clip to a track.
    pub fn add_clip(&mut self, track_id: TrackId, clip: Clip) -> Result<ClipId, TimelineError> {
        if self.find_clip(clip.id()).is_some() {
            return Err(TimelineError::DuplicateClipId(clip.id()));
        }
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        let id = clip.id();
        track.add_clip(clip)?;
        Ok(id)
    }

    /// Removes a clip from a track.
    pub fn remove_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
    ) -> Result<Clip, TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.remove_clip(clip_id)
    }

    /// Returns a transition by track and transition identifier.
    #[must_use]
    pub fn transition(
        &self,
        track_id: TrackId,
        transition_id: TransitionId,
    ) -> Option<&Transition> {
        self.track(track_id)?.transition(transition_id)
    }

    /// Adds a transition between two adjacent clips on a video or audio track.
    pub fn add_transition(
        &mut self,
        track_id: TrackId,
        left_clip_id: ClipId,
        right_clip_id: ClipId,
        duration: Frame,
        kind: TransitionKind,
    ) -> Result<TransitionId, TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        if track
            .transition_between(left_clip_id, right_clip_id)
            .is_some()
        {
            return Err(TimelineError::DuplicateTransition {
                left: left_clip_id,
                right: right_clip_id,
            });
        }
        let transition = Transition::new(left_clip_id, right_clip_id, duration, kind)?;
        validate_transition(track, &transition, None)?;
        let id = transition.id();
        track.add_transition(transition);
        Ok(id)
    }

    /// Removes a transition from a track.
    pub fn remove_transition(
        &mut self,
        track_id: TrackId,
        transition_id: TransitionId,
    ) -> Result<Transition, TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.remove_transition(transition_id)
    }

    /// Changes the duration of a transition.
    pub fn set_transition_duration(
        &mut self,
        track_id: TrackId,
        transition_id: TransitionId,
        duration: Frame,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        let mut transition = track
            .transition(transition_id)
            .cloned()
            .ok_or(TimelineError::TransitionNotFound(transition_id))?;
        transition.set_duration(duration)?;
        validate_transition(track, &transition, Some(transition_id))?;
        *track.transition_mut(transition_id)? = transition;
        Ok(())
    }

    /// Moves a clip to a new start frame on the same track.
    pub fn move_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        new_start: Frame,
    ) -> Result<(), TimelineError> {
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let duration = self.tracks[index].clips[clip_index].range().duration();
        let new_range = TimeRange::new(new_start, duration);
        if let Some(existing) = self.tracks[index].clip_range_conflicts(new_range, Some(clip_id)) {
            return Err(TimelineError::Overlap {
                existing,
                track: track_id,
            });
        }
        self.tracks[index].clips[clip_index].set_range(new_range);
        self.tracks[index].sort_clips();
        self.prune_invalid_transitions();
        Ok(())
    }

    /// Moves a clip to another track and start frame.
    pub fn move_clip_to_track(
        &mut self,
        from_track: TrackId,
        clip_id: ClipId,
        to_track: TrackId,
        new_start: Frame,
    ) -> Result<(), TimelineError> {
        if from_track == to_track {
            return self.move_clip(from_track, clip_id, new_start);
        }
        let from_index = self.track_index(from_track)?;
        let to_index = self.track_index(to_track)?;
        if self.tracks[from_index].locked() {
            return Err(TimelineError::TrackLocked(from_track));
        }
        if self.tracks[to_index].locked() {
            return Err(TimelineError::TrackLocked(to_track));
        }
        let clip_index = self.tracks[from_index].clip_index(clip_id)?;
        let duration = self.tracks[from_index].clips[clip_index].range().duration();
        let new_range = TimeRange::new(new_start, duration);
        if let Some(existing) = self.tracks[to_index].clip_range_conflicts(new_range, None) {
            return Err(TimelineError::Overlap {
                existing,
                track: to_track,
            });
        }
        let mut clip = self.tracks[from_index].remove_clip(clip_id)?;
        clip.set_range(new_range);
        self.tracks[to_index].add_clip(clip)?;
        self.prune_invalid_transitions();
        Ok(())
    }

    /// Splits a clip at a frame strictly inside its range.
    ///
    /// The first half keeps the original identifier. The second half receives a
    /// new identifier and inherits the clip's effects and enabled state.
    pub fn split_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        at: Frame,
    ) -> Result<(ClipId, ClipId), TimelineError> {
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let (first_id, second, first_duration) = {
            let clip = &self.tracks[index].clips[clip_index];
            let range = clip.range();
            if at <= range.start() || at >= range.end() {
                return Err(TimelineError::InvalidSplit {
                    at,
                    start: range.start(),
                    end: range.end(),
                });
            }
            let first_duration = at.saturating_sub(range.start());
            let second_duration = range.end().saturating_sub(at);
            let second_source_start = clip.source_start().saturating_add(first_duration);
            let mut second = Clip::new(
                clip.asset_id(),
                format!("{} (split)", clip.name()),
                TimeRange::new(at, second_duration),
                second_source_start,
            )?;
            for effect in clip.effects() {
                second.add_effect(effect.clone())?;
            }
            second.set_enabled(clip.enabled());
            (clip.id(), second, first_duration)
        };
        let second_id = second.id();
        self.tracks[index].clips[clip_index].set_range(TimeRange::new(
            at.saturating_sub(first_duration),
            first_duration,
        ));
        self.tracks[index].add_clip(second)?;
        self.prune_invalid_transitions();
        Ok((first_id, second_id))
    }

    /// Trims a clip to a new half-open timeline range.
    ///
    /// Trimming the start inward advances the source offset. Trimming outward
    /// is allowed only when the source has enough preceding frames.
    pub fn trim_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        new_start: Frame,
        new_end: Frame,
    ) -> Result<(), TimelineError> {
        if new_end <= new_start {
            return Err(TimelineError::EmptyClip);
        }
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let new_range = TimeRange::new(new_start, new_end.saturating_sub(new_start));
        if let Some(existing) = self.tracks[index].clip_range_conflicts(new_range, Some(clip_id)) {
            return Err(TimelineError::Overlap {
                existing,
                track: track_id,
            });
        }
        let (old_start, old_source_start) = {
            let clip = &self.tracks[index].clips[clip_index];
            (clip.range().start(), clip.source_start())
        };
        let source_start = if new_start >= old_start {
            old_source_start.saturating_add(new_start.saturating_sub(old_start))
        } else {
            let requested = old_start.saturating_sub(new_start);
            if requested > old_source_start {
                return Err(TimelineError::TrimOutOfSource {
                    requested,
                    available: old_source_start,
                });
            }
            old_source_start.saturating_sub(requested)
        };
        let clip = &mut self.tracks[index].clips[clip_index];
        clip.set_range(new_range);
        clip.set_source_start(source_start);
        self.prune_invalid_transitions();
        Ok(())
    }

    /// Moves the shared edit point between two adjacent clips.
    ///
    /// The left clip's out point and the right clip's in point move together.
    /// The right clip's source offset advances or retreats by the same delta so
    /// its visible media stays continuous while its head is trimmed or extended.
    pub fn roll_edit(
        &mut self,
        track_id: TrackId,
        left_clip_id: ClipId,
        right_clip_id: ClipId,
        at: Frame,
    ) -> Result<(), TimelineError> {
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let left_index = self.tracks[index].clip_index(left_clip_id)?;
        let right_index = self.tracks[index].clip_index(right_clip_id)?;
        let (left_start, left_end, right_start, right_end, right_source_start) = {
            let left = &self.tracks[index].clips[left_index];
            let right = &self.tracks[index].clips[right_index];
            (
                left.range().start(),
                left.range().end(),
                right.range().start(),
                right.range().end(),
                right.source_start(),
            )
        };
        if left_index == right_index || left_end != right_start {
            return Err(TimelineError::ClipsNotAdjacent {
                left: left_clip_id,
                right: right_clip_id,
            });
        }
        if at <= left_start || at >= right_end {
            return Err(TimelineError::InvalidRoll {
                at,
                start: left_start,
                end: right_end,
            });
        }
        let delta = i128::from(at.get()) - i128::from(left_end.get());
        let right_source = i128::from(right_source_start.get()) + delta;
        if right_source < 0 {
            let requested = Frame::new(u64::try_from(-right_source).unwrap_or(u64::MAX));
            return Err(TimelineError::TrimOutOfSource {
                requested,
                available: right_source_start,
            });
        }
        let right_source = Frame::new(u64::try_from(right_source).map_err(|_| {
            TimelineError::TrimOutOfSource {
                requested: Frame::new(u64::MAX),
                available: right_source_start,
            }
        })?);
        self.tracks[index].clips[left_index]
            .set_range(TimeRange::new(left_start, at.saturating_sub(left_start)));
        let right = &mut self.tracks[index].clips[right_index];
        right.set_range(TimeRange::new(at, right_end.saturating_sub(at)));
        right.set_source_start(right_source);
        self.prune_invalid_transitions();
        Ok(())
    }

    /// Slides a clip between its neighbours.
    ///
    /// The clip keeps its duration and source range. The previous clip's out
    /// point and the next clip's in point move with the clip so the timeline
    /// remains gapless.
    pub fn slide_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        delta: i64,
    ) -> Result<Vec<ClipId>, TimelineError> {
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let range = self.tracks[index].clips[clip_index].range();
        let previous_index = self.tracks[index]
            .clips
            .iter()
            .position(|clip| clip.range().end() == range.start());
        let next_index = self.tracks[index]
            .clips
            .iter()
            .position(|clip| clip.range().start() == range.end());
        let (Some(previous_index), Some(next_index)) = (previous_index, next_index) else {
            return Err(TimelineError::SlideNeedsNeighbors(clip_id));
        };
        if delta == 0 {
            return Ok(Vec::new());
        }
        let previous = &self.tracks[index].clips[previous_index];
        let next = &self.tracks[index].clips[next_index];
        let (previous_start, previous_end) = (previous.range().start(), previous.range().end());
        let (next_start, next_end, next_source_start) = (
            next.range().start(),
            next.range().end(),
            next.source_start(),
        );
        let delta = i128::from(delta);
        let new_clip_start = i128::from(range.start().get()) + delta;
        let new_clip_end = i128::from(range.end().get()) + delta;
        let new_previous_end = i128::from(previous_end.get()) + delta;
        let new_next_start = i128::from(next_start.get()) + delta;
        let new_next_source = i128::from(next_source_start.get()) + delta;
        if new_clip_start < 0
            || new_previous_end <= i128::from(previous_start.get())
            || new_next_start >= i128::from(next_end.get())
        {
            return Err(TimelineError::EmptyClip);
        }
        if new_next_source < 0 {
            let requested = u64::try_from(-new_next_source).unwrap_or(u64::MAX);
            return Err(TimelineError::TrimOutOfSource {
                requested: Frame::new(requested),
                available: next_source_start,
            });
        }
        let new_clip_start =
            Frame::new(u64::try_from(new_clip_start).map_err(|_| TimelineError::EmptyClip)?);
        let new_clip_end =
            Frame::new(u64::try_from(new_clip_end).map_err(|_| TimelineError::EmptyClip)?);
        let new_previous_end =
            Frame::new(u64::try_from(new_previous_end).map_err(|_| TimelineError::EmptyClip)?);
        let new_next_start =
            Frame::new(u64::try_from(new_next_start).map_err(|_| TimelineError::EmptyClip)?);
        let new_next_source =
            Frame::new(u64::try_from(new_next_source).map_err(|_| TimelineError::EmptyClip)?);
        let previous_id = self.tracks[index].clips[previous_index].id();
        let next_id = self.tracks[index].clips[next_index].id();
        self.tracks[index].clips[previous_index].set_range(TimeRange::new(
            previous_start,
            new_previous_end.saturating_sub(previous_start),
        ));
        self.tracks[index].clips[clip_index].set_range(TimeRange::new(
            new_clip_start,
            new_clip_end.saturating_sub(new_clip_start),
        ));
        self.tracks[index].clips[next_index].set_range(TimeRange::new(
            new_next_start,
            next_end.saturating_sub(new_next_start),
        ));
        self.tracks[index].clips[next_index].set_source_start(new_next_source);
        self.tracks[index].sort_clips();
        self.prune_invalid_transitions();
        Ok(vec![previous_id, clip_id, next_id])
    }

    /// Trims a clip and shifts later clips by the change at its out point.
    ///
    /// This closes or opens the gap after the clip. The trimmed clip keeps its
    /// new range; clips that started at or after the old out point move by the
    /// same signed delta.
    pub fn ripple_trim_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        new_start: Frame,
        new_end: Frame,
    ) -> Result<Vec<ClipId>, TimelineError> {
        if new_end <= new_start {
            return Err(TimelineError::EmptyClip);
        }
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let (old_start, old_end, old_source_start) = {
            let clip = &self.tracks[index].clips[clip_index];
            (
                clip.range().start(),
                clip.range().end(),
                clip.source_start(),
            )
        };
        let source_start = if new_start >= old_start {
            old_source_start.saturating_add(new_start.saturating_sub(old_start))
        } else {
            let requested = old_start.saturating_sub(new_start);
            if requested > old_source_start {
                return Err(TimelineError::TrimOutOfSource {
                    requested,
                    available: old_source_start,
                });
            }
            old_source_start.saturating_sub(requested)
        };
        let new_range = TimeRange::new(new_start, new_end.saturating_sub(new_start));
        if new_start < old_start
            && let Some(existing) = self.tracks[index]
                .clips
                .iter()
                .filter(|clip| clip.id() != clip_id && clip.range().start() < old_end)
                .find(|clip| clip.range().overlaps(new_range))
        {
            return Err(TimelineError::Overlap {
                existing: existing.id(),
                track: track_id,
            });
        }
        let clip = &mut self.tracks[index].clips[clip_index];
        clip.set_range(new_range);
        clip.set_source_start(source_start);

        let mut affected = vec![clip_id];
        if new_end == old_end {
            return Ok(affected);
        }
        if new_end > old_end {
            let shift = new_end.saturating_sub(old_end);
            for clip in &mut self.tracks[index].clips {
                if clip.id() != clip_id && clip.range().start() >= old_end {
                    clip.set_range(TimeRange::new(
                        clip.range().start().saturating_add(shift),
                        clip.range().duration(),
                    ));
                    affected.push(clip.id());
                }
            }
        } else {
            let shift = old_end.saturating_sub(new_end);
            for clip in &mut self.tracks[index].clips {
                if clip.id() != clip_id && clip.range().start() >= old_end {
                    clip.set_range(TimeRange::new(
                        clip.range().start().saturating_sub(shift),
                        clip.range().duration(),
                    ));
                    affected.push(clip.id());
                }
            }
        }
        self.tracks[index].sort_clips();
        self.prune_invalid_transitions();
        Ok(affected)
    }

    /// Duplicates a clip at a new timeline start frame.
    ///
    /// The copy receives a new clip identifier, a `(copy)` name suffix, and the
    /// same source range, effects, and enabled state.
    pub fn duplicate_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        new_start: Frame,
    ) -> Result<ClipId, TimelineError> {
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let source = &self.tracks[index].clips[clip_index];
        let mut duplicate = Clip::new(
            source.asset_id(),
            format!("{} (copy)", source.name()),
            TimeRange::new(new_start, source.range().duration()),
            source.source_start(),
        )?;
        for effect in source.effects() {
            duplicate.add_effect(effect.clone())?;
        }
        duplicate.set_enabled(source.enabled());
        let duplicate_id = duplicate.id();
        self.tracks[index].add_clip(duplicate)?;
        Ok(duplicate_id)
    }

    /// Removes a clip and closes its duration by shifting later clips left.
    ///
    /// Clips that start before the removed clip are unchanged. Clips at or after
    /// the removed clip's end move left by the removed duration.
    pub fn ripple_delete_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
    ) -> Result<Clip, TimelineError> {
        let index = self.track_index(track_id)?;
        if self.tracks[index].locked() {
            return Err(TimelineError::TrackLocked(track_id));
        }
        let clip_index = self.tracks[index].clip_index(clip_id)?;
        let removed = self.tracks[index].clips.remove(clip_index);
        let removed_end = removed.range().end();
        let shift = removed.range().duration();
        for clip in &mut self.tracks[index].clips {
            if clip.range().start() >= removed_end {
                let new_start = clip.range().start().saturating_sub(shift);
                clip.set_range(TimeRange::new(new_start, clip.range().duration()));
            }
        }
        self.prune_invalid_transitions();
        Ok(removed)
    }

    /// Deletes a frame range across unlocked tracks and closes the gap.
    ///
    /// Clips fully inside the range are removed. Clips that overlap an edge are
    /// trimmed. A clip spanning the whole range is split into a head and a tail.
    /// Clips after the range shift left by the range duration.
    pub fn ripple_delete_range(
        &mut self,
        start: Frame,
        end: Frame,
    ) -> Result<Vec<ClipId>, TimelineError> {
        if end <= start {
            return Err(TimelineError::EmptyRange);
        }
        let shift = end.saturating_sub(start);
        let mut affected = Vec::new();
        for track in &mut self.tracks {
            if track.locked() {
                continue;
            }
            let mut next = Vec::with_capacity(track.clips.len() + 1);
            for clip in track.clips.drain(..) {
                let clip_range = clip.range();
                if clip_range.end() <= start {
                    next.push(clip);
                } else if clip_range.start() >= end {
                    let mut clip = clip;
                    clip.set_range(TimeRange::new(
                        clip_range.start().saturating_sub(shift),
                        clip_range.duration(),
                    ));
                    affected.push(clip.id());
                    next.push(clip);
                } else if clip_range.start() < start && clip_range.end() <= end {
                    let mut clip = clip;
                    clip.set_range(TimeRange::new(
                        clip_range.start(),
                        start.saturating_sub(clip_range.start()),
                    ));
                    affected.push(clip.id());
                    next.push(clip);
                } else if clip_range.start() >= start && clip_range.end() > end {
                    let mut clip = clip;
                    clip.set_source_start(
                        clip.source_start()
                            .saturating_add(end.saturating_sub(clip_range.start())),
                    );
                    clip.set_range(TimeRange::new(start, clip_range.end().saturating_sub(end)));
                    affected.push(clip.id());
                    next.push(clip);
                } else if clip_range.start() < start && clip_range.end() > end {
                    let right_source = clip
                        .source_start()
                        .saturating_add(end.saturating_sub(clip_range.start()));
                    let mut right = Clip::new(
                        clip.asset_id(),
                        format!("{} (split)", clip.name()),
                        TimeRange::new(start, clip_range.end().saturating_sub(end)),
                        right_source,
                    )?;
                    for effect in clip.effects() {
                        right.add_effect(effect.clone())?;
                    }
                    right.set_enabled(clip.enabled());
                    let mut left = clip;
                    left.set_range(TimeRange::new(
                        clip_range.start(),
                        start.saturating_sub(clip_range.start()),
                    ));
                    affected.push(left.id());
                    affected.push(right.id());
                    next.push(left);
                    next.push(right);
                } else {
                    affected.push(clip.id());
                }
            }
            track.clips = next;
            track.sort_clips();
        }
        self.prune_invalid_transitions();
        Ok(affected)
    }

    /// Moves a clip's source offset without changing its timeline range.
    pub fn slip_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        new_source_start: Frame,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.clip_mut(clip_id)?.set_source_start(new_source_start);
        self.prune_invalid_transitions();
        Ok(())
    }

    /// Renames a clip.
    pub fn rename_clip(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        name: impl Into<String>,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.clip_mut(clip_id)?.set_name(name)
    }

    /// Enables or disables a clip.
    pub fn set_clip_enabled(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        enabled: bool,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.clip_mut(clip_id)?.set_enabled(enabled);
        Ok(())
    }

    /// Adds an effect to a clip.
    pub fn add_effect(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        effect: EffectInstance,
    ) -> Result<EffectId, TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        let id = effect.id();
        track.clip_mut(clip_id)?.add_effect(effect)?;
        Ok(id)
    }

    /// Removes an effect from a clip.
    pub fn remove_effect(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        effect_id: EffectId,
    ) -> Result<EffectInstance, TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.clip_mut(clip_id)?.remove_effect(effect_id)
    }

    /// Enables or disables an effect on a clip.
    pub fn set_effect_enabled(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        effect_id: EffectId,
        enabled: bool,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        let effect = track
            .clip_mut(clip_id)?
            .effect_mut(effect_id)
            .ok_or(TimelineError::EffectNotFound(effect_id))?;
        effect.set_enabled(enabled);
        Ok(())
    }

    /// Replaces an effect instance on a clip.
    pub fn set_effect(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        effect: EffectInstance,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track.clip_mut(clip_id)?.replace_effect(effect)
    }

    /// Sets a parameter on a clip effect.
    pub fn set_effect_parameter(
        &mut self,
        track_id: TrackId,
        clip_id: ClipId,
        effect_id: EffectId,
        key: impl Into<String>,
        value: ParameterValue,
    ) -> Result<(), TimelineError> {
        let track = self.track_mut(track_id)?;
        ensure_unlocked(track)?;
        track
            .clip_mut(clip_id)?
            .set_effect_parameter(effect_id, key, value)
    }

    /// Returns the exclusive end frame of the last clip on any track.
    #[must_use]
    pub fn duration(&self) -> Frame {
        self.tracks
            .iter()
            .map(Track::duration)
            .max()
            .unwrap_or(Frame::ZERO)
    }

    /// Returns all clips active at a frame, in track order.
    #[must_use]
    pub fn clips_at(&self, frame: Frame) -> Vec<(&Track, &Clip)> {
        self.tracks
            .iter()
            .flat_map(|track| track.clips_at(frame).map(move |clip| (track, clip)))
            .collect()
    }

    /// Removes transitions invalidated by clip edits.
    ///
    /// Structural edits can break adjacency, shrink source handles, or move a
    /// clip away from its transition partner. Commands call this after mutation
    /// so the timeline never retains a transition that cannot render.
    pub fn prune_invalid_transitions(&mut self) {
        for track in &mut self.tracks {
            let invalid = track
                .transitions()
                .iter()
                .filter(|transition| {
                    validate_transition(track, transition, Some(transition.id())).is_err()
                })
                .map(Transition::id)
                .collect::<HashSet<_>>();
            track
                .transitions
                .retain(|transition| !invalid.contains(&transition.id()));
        }
    }

    /// Validates structural invariants after construction or deserialization.
    pub fn validate(&self) -> Result<(), TimelineError> {
        let mut track_ids = HashSet::new();
        let mut clip_ids = HashSet::new();
        let mut transition_ids = HashSet::new();
        for track in &self.tracks {
            if !track_ids.insert(track.id()) {
                return Err(TimelineError::DuplicateTrackId(track.id()));
            }
            if track.name().trim().is_empty() {
                return Err(TimelineError::EmptyTrackName);
            }
            let mut sorted = track.clips().to_vec();
            sorted.sort_by_key(|clip| clip.range().start());
            let mut previous: Option<&Clip> = None;
            for clip in &sorted {
                if !clip_ids.insert(clip.id()) {
                    return Err(TimelineError::DuplicateClipId(clip.id()));
                }
                if clip.range().is_empty() {
                    return Err(TimelineError::EmptyClip);
                }
                if clip.name().trim().is_empty() {
                    return Err(TimelineError::EmptyClipName);
                }
                if let Some(previous) = previous
                    && previous.range().overlaps(clip.range())
                {
                    return Err(TimelineError::Overlap {
                        existing: previous.id(),
                        track: track.id(),
                    });
                }
                previous = Some(clip);
                let mut effect_ids = HashSet::new();
                for effect in clip.effects() {
                    if !effect_ids.insert(effect.id()) {
                        return Err(TimelineError::DuplicateEffect(effect.id()));
                    }
                }
            }
            for transition in track.transitions() {
                if !transition_ids.insert(transition.id()) {
                    return Err(TimelineError::DuplicateTransitionId(transition.id()));
                }
                validate_transition(track, transition, Some(transition.id()))?;
            }
        }
        if let (Some(in_point), Some(out_point)) = (self.in_point, self.out_point)
            && in_point >= out_point
        {
            return Err(TimelineError::InvalidInOut {
                in_point,
                out_point,
            });
        }
        let mut marker_ids = HashSet::new();
        let mut marker_frames = HashSet::new();
        let mut previous_marker_frame: Option<Frame> = None;
        for marker in &self.markers {
            if let Some(previous) = previous_marker_frame
                && marker.frame() < previous
            {
                return Err(TimelineError::UnsortedMarkers {
                    previous,
                    current: marker.frame(),
                });
            }
            if !marker_ids.insert(marker.id()) {
                return Err(TimelineError::DuplicateMarkerId(marker.id()));
            }
            if marker.name().trim().is_empty() {
                return Err(TimelineError::EmptyMarkerName);
            }
            if !marker_frames.insert(marker.frame()) {
                return Err(TimelineError::DuplicateMarkerFrame(marker.frame()));
            }
            previous_marker_frame = Some(marker.frame());
        }
        Ok(())
    }

    fn track_index(&self, id: TrackId) -> Result<usize, TimelineError> {
        self.tracks
            .iter()
            .position(|track| track.id() == id)
            .ok_or(TimelineError::TrackNotFound(id))
    }

    fn track_mut(&mut self, id: TrackId) -> Result<&mut Track, TimelineError> {
        self.tracks
            .iter_mut()
            .find(|track| track.id() == id)
            .ok_or(TimelineError::TrackNotFound(id))
    }

    fn marker_index(&self, id: MarkerId) -> Result<usize, TimelineError> {
        self.markers
            .iter()
            .position(|marker| marker.id() == id)
            .ok_or(TimelineError::MarkerNotFound(id))
    }

    fn marker_mut(&mut self, id: MarkerId) -> Result<&mut Marker, TimelineError> {
        self.markers
            .iter_mut()
            .find(|marker| marker.id() == id)
            .ok_or(TimelineError::MarkerNotFound(id))
    }

    fn sort_markers(&mut self) {
        self.markers.sort_by_key(Marker::frame);
    }
}

fn validate_transition(
    track: &Track,
    transition: &Transition,
    exclude: Option<TransitionId>,
) -> Result<(), TimelineError> {
    let kind_matches_track = match track.kind() {
        TrackKind::Video => !transition.kind().is_audio(),
        TrackKind::Audio => transition.kind().is_audio(),
        TrackKind::Subtitle => false,
    };
    if !kind_matches_track {
        if track.kind() == TrackKind::Subtitle {
            return Err(TimelineError::TransitionUnsupportedTrack(track.id()));
        }
        return Err(TimelineError::TransitionKindMismatch {
            track: track.id(),
            kind: transition.kind(),
        });
    }
    let left = track
        .clip(transition.left_clip_id())
        .ok_or(TimelineError::ClipNotFound(transition.left_clip_id()))?;
    let right = track
        .clip(transition.right_clip_id())
        .ok_or(TimelineError::ClipNotFound(transition.right_clip_id()))?;
    if transition.duration().get() < MIN_TRANSITION_FRAMES {
        return Err(TimelineError::TransitionTooShort(transition.duration()));
    }
    if left.range().end() != right.range().start() {
        return Err(TimelineError::ClipsNotAdjacent {
            left: left.id(),
            right: right.id(),
        });
    }
    if transition.duration() > left.range().duration() {
        return Err(TimelineError::TransitionTooLong {
            duration: transition.duration(),
            available: left.range().duration(),
        });
    }
    if right.source_start() < transition.duration() {
        return Err(TimelineError::InsufficientTransitionHandles {
            required: transition.duration(),
            available: right.source_start(),
        });
    }
    let Some(window) = transition.window(left, right) else {
        return Err(TimelineError::ClipsNotAdjacent {
            left: left.id(),
            right: right.id(),
        });
    };
    for existing in track.transitions() {
        if Some(existing.id()) == exclude {
            continue;
        }
        let Some((existing_left, existing_right)) = track.transition_clips(existing) else {
            continue;
        };
        let Some(existing_window) = existing.window(existing_left, existing_right) else {
            continue;
        };
        if window.overlaps(existing_window) {
            return Err(TimelineError::TransitionOverlap {
                existing: existing.id(),
            });
        }
    }
    Ok(())
}

fn ensure_unlocked(track: &Track) -> Result<(), TimelineError> {
    if track.locked() {
        Err(TimelineError::TrackLocked(track.id()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::AssetId;

    fn timeline_with_clip() -> (Timeline, TrackId, ClipId) {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let clip = Clip::new(
            AssetId::new(),
            "clip",
            TimeRange::new(Frame::new(10), Frame::new(100)),
            Frame::new(50),
        )
        .expect("clip");
        let clip_id = timeline.add_clip(track, clip).expect("add clip");
        (timeline, track, clip_id)
    }

    #[test]
    fn add_move_and_remove_clip() {
        let (mut timeline, track, clip_id) = timeline_with_clip();
        assert_eq!(timeline.duration(), Frame::new(110));
        timeline
            .move_clip(track, clip_id, Frame::new(200))
            .expect("move clip");
        assert_eq!(timeline.duration(), Frame::new(300));
        let removed = timeline.remove_clip(track, clip_id).expect("remove clip");
        assert_eq!(removed.id(), clip_id);
        assert_eq!(timeline.duration(), Frame::ZERO);
    }

    #[test]
    fn overlapping_move_is_rejected() {
        let (mut timeline, track, first) = timeline_with_clip();
        let second = Clip::new(
            AssetId::new(),
            "second",
            TimeRange::new(Frame::new(200), Frame::new(50)),
            Frame::ZERO,
        )
        .expect("clip");
        let second_id = timeline.add_clip(track, second).expect("add second");
        assert!(matches!(
            timeline.move_clip(track, second_id, Frame::new(50)),
            Err(TimelineError::Overlap { .. })
        ));
        assert_eq!(
            timeline.clip(track, first).expect("first").range().start(),
            Frame::new(10)
        );
    }

    #[test]
    fn split_preserves_source_offsets_and_effects() {
        let (mut timeline, track, clip_id) = timeline_with_clip();
        let (first, second) = timeline
            .split_clip(track, clip_id, Frame::new(60))
            .expect("split");
        let first_clip = timeline.clip(track, first).expect("first");
        let second_clip = timeline.clip(track, second).expect("second");
        assert_eq!(
            first_clip.range(),
            TimeRange::new(Frame::new(10), Frame::new(50))
        );
        assert_eq!(first_clip.source_start(), Frame::new(50));
        assert_eq!(
            second_clip.range(),
            TimeRange::new(Frame::new(60), Frame::new(50))
        );
        assert_eq!(second_clip.source_start(), Frame::new(100));
        assert!(matches!(
            timeline.split_clip(track, first, Frame::new(10)),
            Err(TimelineError::InvalidSplit { .. })
        ));
    }

    #[test]
    fn trim_adjusts_source_offset() {
        let (mut timeline, track, clip_id) = timeline_with_clip();
        timeline
            .trim_clip(track, clip_id, Frame::new(30), Frame::new(110))
            .expect("trim");
        let clip = timeline.clip(track, clip_id).expect("clip");
        assert_eq!(clip.range(), TimeRange::new(Frame::new(30), Frame::new(80)));
        assert_eq!(clip.source_start(), Frame::new(70));

        timeline
            .trim_clip(track, clip_id, Frame::ZERO, Frame::new(80))
            .expect("trim outward");
        let clip = timeline.clip(track, clip_id).expect("clip");
        assert_eq!(clip.range(), TimeRange::new(Frame::ZERO, Frame::new(80)));
        assert_eq!(clip.source_start(), Frame::new(40));
    }

    #[test]
    fn trim_cannot_go_before_source_start() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let clip = Clip::new(
            AssetId::new(),
            "clip",
            TimeRange::new(Frame::new(10), Frame::new(100)),
            Frame::ZERO,
        )
        .expect("clip");
        let clip_id = timeline.add_clip(track, clip).expect("add clip");
        assert!(matches!(
            timeline.trim_clip(track, clip_id, Frame::ZERO, Frame::new(100)),
            Err(TimelineError::TrimOutOfSource { requested, available })
                if requested == Frame::new(10) && available == Frame::ZERO
        ));
    }

    #[test]
    fn duplicate_preserves_source_range_and_name() {
        let (mut timeline, track, clip_id) = timeline_with_clip();
        let duplicate = timeline
            .duplicate_clip(track, clip_id, Frame::new(200))
            .expect("duplicate");
        let original = timeline.clip(track, clip_id).expect("original");
        let copy = timeline.clip(track, duplicate).expect("copy");
        assert_ne!(original.id(), copy.id());
        assert_eq!(copy.name(), "clip (copy)");
        assert_eq!(
            copy.range(),
            TimeRange::new(Frame::new(200), Frame::new(100))
        );
        assert_eq!(copy.source_start(), original.source_start());
    }

    #[test]
    fn ripple_delete_closes_the_removed_duration() {
        let (mut timeline, track, first) = timeline_with_clip();
        let second = Clip::new(
            AssetId::new(),
            "second",
            TimeRange::new(Frame::new(200), Frame::new(50)),
            Frame::ZERO,
        )
        .expect("clip");
        let second_id = timeline.add_clip(track, second).expect("add second");
        timeline
            .ripple_delete_clip(track, first)
            .expect("ripple delete");
        assert!(timeline.clip(track, first).is_none());
        assert_eq!(
            timeline
                .clip(track, second_id)
                .expect("second")
                .range()
                .start(),
            Frame::new(100)
        );
        assert_eq!(timeline.duration(), Frame::new(150));
    }

    #[test]
    fn slip_changes_only_the_source_offset() {
        let (mut timeline, track, clip_id) = timeline_with_clip();
        let before = timeline.clip(track, clip_id).expect("clip").range();
        timeline
            .slip_clip(track, clip_id, Frame::new(80))
            .expect("slip");
        let clip = timeline.clip(track, clip_id).expect("clip");
        assert_eq!(clip.source_start(), Frame::new(80));
        assert_eq!(clip.range(), before);
    }

    #[test]
    fn markers_are_sorted_and_unique_per_frame() {
        let mut timeline = Timeline::new();
        let late = Marker::new(Frame::new(100), "Late", MarkerColor::Blue).expect("marker");
        let late_id = late.id();
        timeline.add_marker(late).expect("add late marker");
        let early = Marker::new(Frame::new(50), "Early", MarkerColor::Green).expect("marker");
        let early_id = early.id();
        timeline.add_marker(early).expect("add early marker");
        assert_eq!(
            timeline
                .markers()
                .iter()
                .map(|marker| marker.frame().get())
                .collect::<Vec<_>>(),
            vec![50, 100]
        );
        assert!(matches!(
            timeline.add_marker(
                Marker::new(Frame::new(50), "Duplicate", MarkerColor::Red).expect("marker")
            ),
            Err(TimelineError::DuplicateMarkerFrame(frame)) if frame == Frame::new(50)
        ));

        timeline
            .move_marker(late_id, Frame::new(25))
            .expect("move marker");
        assert_eq!(timeline.markers()[0].id(), late_id);
        timeline
            .rename_marker(early_id, "Renamed")
            .expect("rename marker");
        timeline
            .set_marker_color(early_id, MarkerColor::Purple)
            .expect("recolor marker");
        assert_eq!(timeline.marker(early_id).expect("marker").name(), "Renamed");
        assert_eq!(
            timeline.marker(early_id).expect("marker").color(),
            MarkerColor::Purple
        );
        timeline.remove_marker(early_id).expect("remove marker");
        assert!(timeline.marker(early_id).is_none());
    }

    #[test]
    fn validate_rejects_unsorted_markers_from_deserialized_data() {
        let mut timeline = Timeline::new();
        timeline
            .markers
            .push(Marker::new(Frame::new(100), "Late", MarkerColor::Blue).expect("marker"));
        timeline
            .markers
            .push(Marker::new(Frame::new(50), "Early", MarkerColor::Green).expect("marker"));
        assert!(matches!(
            timeline.validate(),
            Err(TimelineError::UnsortedMarkers { previous, current })
                if previous == Frame::new(100) && current == Frame::new(50)
        ));
    }

    #[test]
    fn validate_rejects_invalid_in_out_points_from_deserialized_data() {
        let mut timeline = Timeline::new();
        timeline.in_point = Some(Frame::new(50));
        timeline.out_point = Some(Frame::new(40));
        assert!(matches!(
            timeline.validate(),
            Err(TimelineError::InvalidInOut { .. })
        ));
    }

    #[test]
    fn in_out_points_define_the_work_range() {
        let mut timeline = Timeline::new();
        assert!(timeline.work_range().is_none());
        timeline.set_in_point(Frame::new(10)).expect("in point");
        timeline.set_out_point(Frame::new(40)).expect("out point");
        assert_eq!(
            timeline.work_range(),
            Some(TimeRange::new(Frame::new(10), Frame::new(30)))
        );
        assert!(matches!(
            timeline.set_in_point(Frame::new(40)),
            Err(TimelineError::InvalidInOut { .. })
        ));
        assert!(matches!(
            timeline.set_out_point(Frame::new(10)),
            Err(TimelineError::InvalidInOut { .. })
        ));
        timeline.clear_in_out();
        assert!(timeline.in_point().is_none());
        assert!(timeline.out_point().is_none());
        assert!(timeline.work_range().is_none());
    }

    #[test]
    fn ripple_delete_range_splits_spanning_clips_and_closes_gaps() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let first = add_test_clip(&mut timeline, track, "first", 0, 20, 100);
        let spanning = add_test_clip(&mut timeline, track, "spanning", 30, 40, 200);
        let after = add_test_clip(&mut timeline, track, "after", 70, 20, 300);
        let last = add_test_clip(&mut timeline, track, "last", 100, 10, 400);

        let affected = timeline
            .ripple_delete_range(Frame::new(40), Frame::new(60))
            .expect("delete range");

        assert_eq!(
            timeline.clip(track, first).expect("first").range(),
            TimeRange::new(Frame::ZERO, Frame::new(20))
        );
        assert_eq!(
            timeline.clip(track, spanning).expect("spanning").range(),
            TimeRange::new(Frame::new(30), Frame::new(10))
        );
        assert_eq!(
            timeline.clip(track, after).expect("after").range(),
            TimeRange::new(Frame::new(50), Frame::new(20))
        );
        assert_eq!(
            timeline.clip(track, last).expect("last").range(),
            TimeRange::new(Frame::new(80), Frame::new(10))
        );
        assert_eq!(affected.len(), 4);
        assert!(affected.contains(&spanning));
        assert!(affected.contains(&after));
        assert!(affected.contains(&last));

        let tail = timeline
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .find(|clip| clip.range() == TimeRange::new(Frame::new(40), Frame::new(10)))
            .expect("split tail");
        assert_eq!(tail.source_start(), Frame::new(230));
        timeline.validate().expect("valid timeline");
    }

    #[test]
    fn ripple_delete_range_handles_edges_and_fully_covered_clips() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let kept = add_test_clip(&mut timeline, track, "kept", 0, 5, 100);
        let head = add_test_clip(&mut timeline, track, "head", 5, 7, 200);
        let removed = add_test_clip(&mut timeline, track, "removed", 12, 6, 300);
        let tail = add_test_clip(&mut timeline, track, "tail", 18, 7, 400);
        let shifted = add_test_clip(&mut timeline, track, "shifted", 25, 10, 500);

        let affected = timeline
            .ripple_delete_range(Frame::new(10), Frame::new(20))
            .expect("delete range");

        assert_eq!(
            timeline.clip(track, kept).expect("kept").range(),
            TimeRange::new(Frame::ZERO, Frame::new(5))
        );
        assert_eq!(
            timeline.clip(track, head).expect("head").range(),
            TimeRange::new(Frame::new(5), Frame::new(5))
        );
        assert!(timeline.clip(track, removed).is_none());
        assert_eq!(
            timeline.clip(track, tail).expect("tail").range(),
            TimeRange::new(Frame::new(10), Frame::new(5))
        );
        assert_eq!(
            timeline.clip(track, tail).expect("tail").source_start(),
            Frame::new(402)
        );
        assert_eq!(
            timeline.clip(track, shifted).expect("shifted").range(),
            TimeRange::new(Frame::new(15), Frame::new(10))
        );
        assert_eq!(affected.len(), 4);
        assert!(affected.contains(&removed));
        timeline.validate().expect("valid timeline");
    }

    #[test]
    fn ripple_delete_range_skips_locked_tracks() {
        let mut timeline = Timeline::new();
        let video = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("video track");
        let audio = timeline
            .add_track("Audio 1", TrackKind::Audio)
            .expect("audio track");
        let locked_clip = add_test_clip(&mut timeline, video, "locked", 0, 100, 0);
        let audio_clip = add_test_clip(&mut timeline, audio, "audio", 0, 100, 0);
        timeline.set_track_locked(video, true).expect("lock");

        let affected = timeline
            .ripple_delete_range(Frame::ZERO, Frame::new(10))
            .expect("delete range");

        assert_eq!(
            timeline.clip(video, locked_clip).expect("locked").range(),
            TimeRange::new(Frame::ZERO, Frame::new(100))
        );
        assert_eq!(
            timeline.clip(audio, audio_clip).expect("audio").range(),
            TimeRange::new(Frame::ZERO, Frame::new(90))
        );
        assert_eq!(affected, vec![audio_clip]);
    }

    #[test]
    fn roll_edit_moves_the_shared_boundary_and_right_source() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let left = add_test_clip(&mut timeline, track, "left", 0, 50, 100);
        let right = add_test_clip(&mut timeline, track, "right", 50, 50, 200);

        timeline
            .roll_edit(track, left, right, Frame::new(60))
            .expect("roll right");
        assert_eq!(
            timeline.clip(track, left).expect("left").range(),
            TimeRange::new(Frame::ZERO, Frame::new(60))
        );
        let right_clip = timeline.clip(track, right).expect("right");
        assert_eq!(
            right_clip.range(),
            TimeRange::new(Frame::new(60), Frame::new(40))
        );
        assert_eq!(right_clip.source_start(), Frame::new(210));

        timeline
            .roll_edit(track, left, right, Frame::new(40))
            .expect("roll left");
        assert_eq!(
            timeline.clip(track, left).expect("left").range(),
            TimeRange::new(Frame::ZERO, Frame::new(40))
        );
        let right_clip = timeline.clip(track, right).expect("right");
        assert_eq!(
            right_clip.range(),
            TimeRange::new(Frame::new(40), Frame::new(60))
        );
        assert_eq!(right_clip.source_start(), Frame::new(190));
        timeline.validate().expect("valid timeline");
    }

    #[test]
    fn roll_edit_rejects_non_adjacent_or_out_of_bounds_edits() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let left = add_test_clip(&mut timeline, track, "left", 0, 50, 100);
        let right = add_test_clip(&mut timeline, track, "right", 60, 40, 200);
        assert!(matches!(
            timeline.roll_edit(track, left, right, Frame::new(55)),
            Err(TimelineError::ClipsNotAdjacent { .. })
        ));
        let adjacent = add_test_clip(&mut timeline, track, "adjacent", 50, 10, 0);
        assert!(matches!(
            timeline.roll_edit(track, left, adjacent, Frame::ZERO),
            Err(TimelineError::InvalidRoll { .. })
        ));
        assert!(matches!(
            timeline.roll_edit(track, left, adjacent, Frame::new(60)),
            Err(TimelineError::InvalidRoll { .. })
        ));
    }

    #[test]
    fn roll_edit_cannot_move_past_the_right_source_start() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let left = add_test_clip(&mut timeline, track, "left", 0, 50, 100);
        let right = add_test_clip(&mut timeline, track, "right", 50, 50, 0);
        assert!(matches!(
            timeline.roll_edit(track, left, right, Frame::new(40)),
            Err(TimelineError::TrimOutOfSource { .. })
        ));
    }

    #[test]
    fn ripple_trim_shifts_later_clips_by_the_out_point_delta() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let first = add_test_clip(&mut timeline, track, "first", 0, 50, 100);
        let second = add_test_clip(&mut timeline, track, "second", 60, 20, 200);
        let third = add_test_clip(&mut timeline, track, "third", 100, 20, 300);

        let affected = timeline
            .ripple_trim_clip(track, first, Frame::ZERO, Frame::new(40))
            .expect("trim shorter");
        assert_eq!(
            timeline.clip(track, first).expect("first").range(),
            TimeRange::new(Frame::ZERO, Frame::new(40))
        );
        assert_eq!(
            timeline.clip(track, second).expect("second").range(),
            TimeRange::new(Frame::new(50), Frame::new(20))
        );
        assert_eq!(
            timeline.clip(track, third).expect("third").range(),
            TimeRange::new(Frame::new(90), Frame::new(20))
        );
        assert_eq!(affected, vec![first, second, third]);

        let affected = timeline
            .ripple_trim_clip(track, first, Frame::ZERO, Frame::new(55))
            .expect("trim longer");
        assert_eq!(
            timeline.clip(track, first).expect("first").range(),
            TimeRange::new(Frame::ZERO, Frame::new(55))
        );
        assert_eq!(
            timeline.clip(track, second).expect("second").range(),
            TimeRange::new(Frame::new(65), Frame::new(20))
        );
        assert_eq!(
            timeline.clip(track, third).expect("third").range(),
            TimeRange::new(Frame::new(105), Frame::new(20))
        );
        assert_eq!(affected, vec![first, second, third]);
        timeline.validate().expect("valid timeline");
    }

    #[test]
    fn ripple_trim_adjusts_source_offsets_and_rejects_overlaps() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let previous = add_test_clip(&mut timeline, track, "previous", 0, 5, 0);
        let target = add_test_clip(&mut timeline, track, "target", 10, 20, 100);

        timeline
            .ripple_trim_clip(track, target, Frame::new(12), Frame::new(30))
            .expect("trim head");
        let clip = timeline.clip(track, target).expect("target");
        assert_eq!(clip.range(), TimeRange::new(Frame::new(12), Frame::new(18)));
        assert_eq!(clip.source_start(), Frame::new(102));

        assert!(matches!(
            timeline.ripple_trim_clip(track, target, Frame::new(3), Frame::new(30)),
            Err(TimelineError::Overlap { .. })
        ));
        assert_eq!(
            timeline.clip(track, previous).expect("previous").range(),
            TimeRange::new(Frame::ZERO, Frame::new(5))
        );
    }

    #[test]
    fn ripple_trim_cannot_move_before_the_source_start() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let clip = add_test_clip(&mut timeline, track, "clip", 10, 20, 0);
        assert!(matches!(
            timeline.ripple_trim_clip(track, clip, Frame::new(5), Frame::new(30)),
            Err(TimelineError::TrimOutOfSource { .. })
        ));
    }

    #[test]
    fn ripple_delete_range_rejects_empty_ranges() {
        let mut timeline = Timeline::new();
        assert!(matches!(
            timeline.ripple_delete_range(Frame::new(10), Frame::new(10)),
            Err(TimelineError::EmptyRange)
        ));
    }

    #[test]
    fn slide_moves_the_clip_and_its_neighbours() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let previous = add_test_clip(&mut timeline, track, "previous", 0, 10, 100);
        let middle = add_test_clip(&mut timeline, track, "middle", 10, 10, 200);
        let next = add_test_clip(&mut timeline, track, "next", 20, 10, 300);

        let affected = timeline.slide_clip(track, middle, 2).expect("slide later");
        assert_eq!(affected, vec![previous, middle, next]);
        assert_eq!(
            timeline.clip(track, previous).expect("previous").range(),
            TimeRange::new(Frame::ZERO, Frame::new(12))
        );
        assert_eq!(
            timeline.clip(track, middle).expect("middle").range(),
            TimeRange::new(Frame::new(12), Frame::new(10))
        );
        let next_clip = timeline.clip(track, next).expect("next");
        assert_eq!(
            next_clip.range(),
            TimeRange::new(Frame::new(22), Frame::new(8))
        );
        assert_eq!(next_clip.source_start(), Frame::new(302));
        assert_eq!(
            timeline.clip(track, middle).expect("middle").source_start(),
            Frame::new(200)
        );
        timeline.validate().expect("valid timeline");
    }

    #[test]
    fn slide_can_move_earlier_and_rejects_missing_neighbours() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let previous = add_test_clip(&mut timeline, track, "previous", 0, 10, 100);
        let middle = add_test_clip(&mut timeline, track, "middle", 10, 10, 200);
        let next = add_test_clip(&mut timeline, track, "next", 20, 10, 300);

        timeline
            .slide_clip(track, middle, -2)
            .expect("slide earlier");
        assert_eq!(
            timeline.clip(track, previous).expect("previous").range(),
            TimeRange::new(Frame::ZERO, Frame::new(8))
        );
        assert_eq!(
            timeline.clip(track, middle).expect("middle").range(),
            TimeRange::new(Frame::new(8), Frame::new(10))
        );
        let next_clip = timeline.clip(track, next).expect("next");
        assert_eq!(
            next_clip.range(),
            TimeRange::new(Frame::new(18), Frame::new(12))
        );
        assert_eq!(next_clip.source_start(), Frame::new(298));

        assert!(matches!(
            timeline.slide_clip(track, previous, 1),
            Err(TimelineError::SlideNeedsNeighbors(_))
        ));
        assert!(matches!(
            timeline.slide_clip(track, next, 1),
            Err(TimelineError::SlideNeedsNeighbors(_))
        ));
        assert!(
            timeline
                .slide_clip(track, middle, 0)
                .expect("no-op")
                .is_empty()
        );
    }

    #[test]
    fn slide_rejects_moves_that_exhaust_a_neighbour() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        add_test_clip(&mut timeline, track, "previous", 0, 1, 100);
        let middle = add_test_clip(&mut timeline, track, "middle", 1, 10, 200);
        add_test_clip(&mut timeline, track, "next", 11, 10, 300);

        assert!(matches!(
            timeline.slide_clip(track, middle, -1),
            Err(TimelineError::EmptyClip)
        ));
        assert!(matches!(
            timeline.slide_clip(track, middle, 10),
            Err(TimelineError::EmptyClip)
        ));
    }

    #[test]
    fn slide_rejects_a_negative_next_source_offset() {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        add_test_clip(&mut timeline, track, "previous", 0, 10, 100);
        let middle = add_test_clip(&mut timeline, track, "middle", 10, 10, 200);
        add_test_clip(&mut timeline, track, "next", 20, 10, 0);

        assert!(matches!(
            timeline.slide_clip(track, middle, -1),
            Err(TimelineError::TrimOutOfSource { .. })
        ));
    }

    fn add_test_clip(
        timeline: &mut Timeline,
        track: TrackId,
        name: &str,
        start: u64,
        duration: u64,
        source_start: u64,
    ) -> ClipId {
        let clip = Clip::new(
            AssetId::new(),
            name,
            TimeRange::new(Frame::new(start), Frame::new(duration)),
            Frame::new(source_start),
        )
        .expect("clip");
        timeline.add_clip(track, clip).expect("add clip")
    }

    #[test]
    fn tracks_can_be_reordered() {
        let mut timeline = Timeline::new();
        let first = timeline
            .add_track("First", TrackKind::Video)
            .expect("track");
        let second = timeline
            .add_track("Second", TrackKind::Video)
            .expect("track");
        let third = timeline
            .add_track("Third", TrackKind::Video)
            .expect("track");
        timeline.move_track(first, 2).expect("move first");
        assert_eq!(
            timeline.tracks().iter().map(Track::id).collect::<Vec<_>>(),
            vec![second, third, first]
        );
        timeline.move_track(first, 0).expect("move first back");
        assert_eq!(timeline.tracks()[0].id(), first);
        assert!(matches!(
            timeline.move_track(first, 3),
            Err(TimelineError::TrackIndexOutOfBounds { .. })
        ));
    }

    #[test]
    fn locked_tracks_reject_edits() {
        let (mut timeline, track, clip_id) = timeline_with_clip();
        timeline.set_track_locked(track, true).expect("lock");
        assert!(matches!(
            timeline.move_clip(track, clip_id, Frame::ZERO),
            Err(TimelineError::TrackLocked(id)) if id == track
        ));
        assert!(matches!(
            timeline.remove_clip(track, clip_id),
            Err(TimelineError::TrackLocked(id)) if id == track
        ));
    }

    #[test]
    fn tracks_without_state_flags_load_with_defaults() {
        let json = r#"{
            "tracks": [{
                "id": "2f3c9a5e-7f11-4a0b-9b1c-0d4a3f1e8c21",
                "name": "Legacy",
                "kind": "video",
                "clips": []
            }]
        }"#;
        let timeline: Timeline = serde_json::from_str(json).expect("legacy timeline");
        let track = &timeline.tracks()[0];
        assert!(!track.muted());
        assert!(!track.solo());
        assert!(!track.locked());
    }

    #[test]
    fn validate_detects_overlaps_in_deserialized_data() {
        let (mut timeline, track, _) = timeline_with_clip();
        let overlapping = Clip::new(
            AssetId::new(),
            "overlap",
            TimeRange::new(Frame::new(20), Frame::new(10)),
            Frame::ZERO,
        )
        .expect("clip");
        // Bypass add_clip validation to simulate malformed project data.
        let index = timeline
            .tracks
            .iter()
            .position(|candidate| candidate.id() == track)
            .expect("track");
        timeline.tracks[index].clips.push(overlapping);
        assert!(matches!(
            timeline.validate(),
            Err(TimelineError::Overlap { .. })
        ));
    }

    #[test]
    fn clips_at_returns_active_clips() {
        let (timeline, track, clip_id) = timeline_with_clip();
        let active = timeline.clips_at(Frame::new(50));
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].0.id(), track);
        assert_eq!(active[0].1.id(), clip_id);
        assert!(timeline.clips_at(Frame::new(200)).is_empty());
    }

    fn timeline_with_adjacent_clips() -> (Timeline, TrackId, ClipId, ClipId) {
        let mut timeline = Timeline::new();
        let track = timeline
            .add_track("Video 1", TrackKind::Video)
            .expect("track");
        let left = Clip::new(
            AssetId::new(),
            "left",
            TimeRange::new(Frame::ZERO, Frame::new(50)),
            Frame::ZERO,
        )
        .expect("left clip");
        let right = Clip::new(
            AssetId::new(),
            "right",
            TimeRange::new(Frame::new(50), Frame::new(50)),
            Frame::new(20),
        )
        .expect("right clip");
        let left_id = timeline.add_clip(track, left).expect("add left");
        let right_id = timeline.add_clip(track, right).expect("add right");
        (timeline, track, left_id, right_id)
    }

    #[test]
    fn transitions_validate_and_update_duration() {
        let (mut timeline, track, left, right) = timeline_with_adjacent_clips();
        let transition = timeline
            .add_transition(
                track,
                left,
                right,
                Frame::new(10),
                TransitionKind::CrossDissolve,
            )
            .expect("add transition");
        let stored = timeline.transition(track, transition).expect("transition");
        assert_eq!(stored.duration(), Frame::new(10));
        assert_eq!(timeline.tracks()[0].transitions().len(), 1);
        timeline
            .set_transition_duration(track, transition, Frame::new(12))
            .expect("resize");
        assert_eq!(
            timeline
                .transition(track, transition)
                .expect("transition")
                .duration(),
            Frame::new(12)
        );
        timeline
            .remove_transition(track, transition)
            .expect("remove");
        assert!(timeline.transition(track, transition).is_none());
    }

    #[test]
    fn transitions_reject_bad_handles_durations_and_adjacency() {
        let (mut timeline, track, left, right) = timeline_with_adjacent_clips();
        assert!(matches!(
            timeline.add_transition(
                track,
                left,
                right,
                Frame::new(1),
                TransitionKind::CrossDissolve
            ),
            Err(TimelineError::TransitionTooShort(_))
        ));
        assert!(matches!(
            timeline.add_transition(
                track,
                left,
                right,
                Frame::new(21),
                TransitionKind::CrossDissolve
            ),
            Err(TimelineError::InsufficientTransitionHandles { .. })
        ));
        let other = timeline
            .add_clip(
                track,
                Clip::new(
                    AssetId::new(),
                    "other",
                    TimeRange::new(Frame::new(200), Frame::new(20)),
                    Frame::new(20),
                )
                .expect("clip"),
            )
            .expect("add other");
        assert!(matches!(
            timeline.add_transition(
                track,
                left,
                other,
                Frame::new(10),
                TransitionKind::CrossDissolve
            ),
            Err(TimelineError::ClipsNotAdjacent { .. })
        ));
        assert!(matches!(
            timeline.add_transition(
                track,
                left,
                right,
                Frame::new(60),
                TransitionKind::CrossDissolve
            ),
            Err(TimelineError::TransitionTooLong { .. })
        ));
        assert!(
            timeline
                .add_transition(
                    track,
                    left,
                    right,
                    Frame::new(10),
                    TransitionKind::CrossDissolve
                )
                .is_ok()
        );
        assert!(matches!(
            timeline.add_transition(
                track,
                left,
                right,
                Frame::new(10),
                TransitionKind::CrossDissolve
            ),
            Err(TimelineError::DuplicateTransition { .. })
        ));
    }

    #[test]
    fn audio_transitions_require_matching_track_and_kind() {
        let (mut timeline, video_track, video_left, video_right) = timeline_with_adjacent_clips();
        assert!(matches!(
            timeline.add_transition(
                video_track,
                video_left,
                video_right,
                Frame::new(10),
                TransitionKind::AudioCrossfade
            ),
            Err(TimelineError::TransitionKindMismatch { .. })
        ));

        let audio_track = timeline
            .add_track("Audio 1", TrackKind::Audio)
            .expect("audio track");
        let left = Clip::new(
            AssetId::new(),
            "audio left",
            TimeRange::new(Frame::ZERO, Frame::new(50)),
            Frame::ZERO,
        )
        .expect("left clip");
        let right = Clip::new(
            AssetId::new(),
            "audio right",
            TimeRange::new(Frame::new(50), Frame::new(50)),
            Frame::new(20),
        )
        .expect("right clip");
        let left_id = timeline.add_clip(audio_track, left).expect("add left");
        let right_id = timeline.add_clip(audio_track, right).expect("add right");
        assert!(matches!(
            timeline.add_transition(
                audio_track,
                left_id,
                right_id,
                Frame::new(10),
                TransitionKind::CrossDissolve
            ),
            Err(TimelineError::TransitionKindMismatch { .. })
        ));
        let transition = timeline
            .add_transition(
                audio_track,
                left_id,
                right_id,
                Frame::new(10),
                TransitionKind::AudioCrossfade,
            )
            .expect("audio transition");
        assert_eq!(
            timeline
                .transition(audio_track, transition)
                .expect("transition")
                .kind(),
            TransitionKind::AudioCrossfade
        );
        timeline.validate().expect("valid timeline");
    }

    #[test]
    fn transitions_are_pruned_when_handles_disappear() {
        let (mut timeline, track, left, right) = timeline_with_adjacent_clips();
        timeline
            .add_transition(
                track,
                left,
                right,
                Frame::new(10),
                TransitionKind::CrossDissolve,
            )
            .expect("transition");
        timeline
            .slip_clip(track, right, Frame::new(5))
            .expect("slip");
        assert!(timeline.tracks()[0].transitions().is_empty());
    }
}
