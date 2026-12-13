//! Timeline container and editing operations.

use std::collections::HashSet;

use beacon_core::{ClipId, EffectId, Frame, TimeRange, TrackId};
use beacon_effects::{EffectInstance, ParameterValue};
use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::error::TimelineError;
use crate::track::{Track, TrackKind};

/// An ordered collection of tracks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    tracks: Vec<Track>,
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

    /// Locks or unlocks a track.
    pub fn set_track_locked(&mut self, id: TrackId, locked: bool) -> Result<(), TimelineError> {
        self.track_mut(id)?.set_locked(locked);
        Ok(())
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
        Ok(())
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
        Ok(removed)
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

    /// Validates structural invariants after construction or deserialization.
    pub fn validate(&self) -> Result<(), TimelineError> {
        let mut track_ids = HashSet::new();
        let mut clip_ids = HashSet::new();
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
}
