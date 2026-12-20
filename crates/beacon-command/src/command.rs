//! The structured editing command set.

use beacon_core::{AssetId, ClipId, EffectId, Frame, MarkerId, TimeRange, TrackId, TransitionId};
use beacon_effects::{
    EffectDefinition, EffectError, EffectInstance, EffectRegistry, Keyframe, KeyframeInterpolation,
    ParameterValue,
};
use beacon_media::{MediaAsset, MediaKind};
use beacon_project::{Project, ProjectSettings};
use beacon_timeline::{Clip, Marker, MarkerColor, TimelineError, TrackKind, TransitionKind};
use serde::{Deserialize, Serialize};

use crate::error::CommandError;
use crate::result::{CommandResult, EntityRef};

/// A serializable editing operation.
///
/// Commands are the single mutation path for project data. The UI, tests, and
/// future AI/MCP bridge all apply edits through this type, which keeps undo,
/// validation, and external automation consistent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Renames the project.
    RenameProject {
        /// New project name.
        name: String,
    },
    /// Replaces project settings.
    SetProjectSettings {
        /// New settings.
        settings: ProjectSettings,
    },
    /// Adds a track.
    AddTrack {
        /// Track name.
        name: String,
        /// Track kind.
        kind: TrackKind,
    },
    /// Removes a track and its clips.
    RemoveTrack {
        /// Track to remove.
        track_id: TrackId,
    },
    /// Renames a track.
    RenameTrack {
        /// Track to rename.
        track_id: TrackId,
        /// New name.
        name: String,
    },
    /// Moves a track to a new position in composite order.
    MoveTrack {
        /// Track to move.
        track_id: TrackId,
        /// Destination index, zero-based from the bottom.
        new_index: usize,
    },
    /// Mutes or unmutes a track.
    SetTrackMuted {
        /// Track to update.
        track_id: TrackId,
        /// New mute state.
        muted: bool,
    },
    /// Solos or unsolos a track.
    SetTrackSolo {
        /// Track to update.
        track_id: TrackId,
        /// New solo state.
        solo: bool,
    },
    /// Locks or unlocks a track.
    SetTrackLocked {
        /// Track to update.
        track_id: TrackId,
        /// New lock state.
        locked: bool,
    },
    /// Adds a timeline marker.
    AddMarker {
        /// Marker frame.
        frame: Frame,
        /// Marker name.
        name: String,
        /// Marker colour.
        color: MarkerColor,
    },
    /// Removes a timeline marker.
    RemoveMarker {
        /// Marker to remove.
        marker_id: MarkerId,
    },
    /// Moves a timeline marker to another frame.
    MoveMarker {
        /// Marker to move.
        marker_id: MarkerId,
        /// New frame.
        frame: Frame,
    },
    /// Renames a timeline marker.
    RenameMarker {
        /// Marker to rename.
        marker_id: MarkerId,
        /// New name.
        name: String,
    },
    /// Changes a timeline marker colour.
    SetMarkerColor {
        /// Marker to update.
        marker_id: MarkerId,
        /// New colour.
        color: MarkerColor,
    },
    /// Sets the timeline in point.
    SetInPoint {
        /// In point frame.
        frame: Frame,
    },
    /// Sets the timeline out point.
    SetOutPoint {
        /// Out point frame.
        frame: Frame,
    },
    /// Clears the timeline in and out points.
    ClearInOut,
    /// Deletes a frame range across unlocked tracks and closes the gap.
    RippleDeleteRange {
        /// Inclusive start frame.
        start: Frame,
        /// Exclusive end frame.
        end: Frame,
    },
    /// Adds a clip to a track.
    AddClip {
        /// Destination track.
        track_id: TrackId,
        /// Source media asset.
        asset_id: AssetId,
        /// Clip name.
        name: String,
        /// Timeline start frame.
        start: Frame,
        /// Timeline duration in frames.
        duration: Frame,
        /// First source frame.
        source_start: Frame,
    },
    /// Inserts a copy of a clip at a new start frame.
    InsertClip {
        /// Destination track.
        track_id: TrackId,
        /// Clip template to copy.
        clip: Clip,
        /// Timeline start for the copy.
        new_start: Frame,
    },
    /// Removes a clip.
    RemoveClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to remove.
        clip_id: ClipId,
    },
    /// Removes a clip and closes its duration by shifting later clips left.
    RippleDeleteClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to remove.
        clip_id: ClipId,
    },
    /// Duplicates a clip at a new timeline start frame.
    DuplicateClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to duplicate.
        clip_id: ClipId,
        /// Timeline start for the copy.
        new_start: Frame,
    },
    /// Moves a clip's source offset without moving it on the timeline.
    SlipClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to slip.
        clip_id: ClipId,
        /// Signed source-frame offset.
        delta: i64,
    },
    /// Slides a clip between its neighbours, moving their shared edit points.
    SlideClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to slide.
        clip_id: ClipId,
        /// Signed timeline-frame offset.
        delta: i64,
    },
    /// Moves a clip on its current track.
    MoveClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to move.
        clip_id: ClipId,
        /// New timeline start frame.
        new_start: Frame,
    },
    /// Moves a clip to another track.
    MoveClipToTrack {
        /// Source track.
        from_track: TrackId,
        /// Clip to move.
        clip_id: ClipId,
        /// Destination track.
        to_track: TrackId,
        /// New timeline start frame.
        new_start: Frame,
    },
    /// Splits a clip at a frame.
    SplitClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to split.
        clip_id: ClipId,
        /// Frame at which to split.
        at: Frame,
    },
    /// Trims a clip to a new timeline range.
    TrimClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to trim.
        clip_id: ClipId,
        /// New inclusive start frame.
        new_start: Frame,
        /// New exclusive end frame.
        new_end: Frame,
    },
    /// Rolls the shared edit point between two adjacent clips.
    RollEdit {
        /// Track containing both clips.
        track_id: TrackId,
        /// Left clip.
        left_clip_id: ClipId,
        /// Right clip.
        right_clip_id: ClipId,
        /// New shared edit point.
        at: Frame,
    },
    /// Trims a clip and shifts later clips by the change at its out point.
    RippleTrimClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to trim.
        clip_id: ClipId,
        /// New inclusive start frame.
        new_start: Frame,
        /// New exclusive end frame.
        new_end: Frame,
    },
    /// Adds a transition between two adjacent clips.
    AddTransition {
        /// Track containing both clips.
        track_id: TrackId,
        /// Outgoing clip.
        left_clip_id: ClipId,
        /// Incoming clip.
        right_clip_id: ClipId,
        /// Transition duration in frames.
        duration: Frame,
        /// Transition kind.
        kind: TransitionKind,
    },
    /// Removes a transition.
    RemoveTransition {
        /// Track containing the transition.
        track_id: TrackId,
        /// Transition to remove.
        transition_id: TransitionId,
    },
    /// Changes a transition duration.
    SetTransitionDuration {
        /// Track containing the transition.
        track_id: TrackId,
        /// Transition to update.
        transition_id: TransitionId,
        /// New duration in frames.
        duration: Frame,
    },
    /// Renames a clip.
    RenameClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to rename.
        clip_id: ClipId,
        /// New name.
        name: String,
    },
    /// Enables or disables a clip.
    SetClipEnabled {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// New enabled state.
        enabled: bool,
    },
    /// Adds an effect instance to a clip.
    AddEffect {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Configured effect.
        effect: EffectInstance,
    },
    /// Removes an effect instance from a clip.
    RemoveEffect {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Effect to remove.
        effect_id: EffectId,
    },
    /// Enables or disables an effect instance.
    SetEffectEnabled {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Effect to update.
        effect_id: EffectId,
        /// New enabled state.
        enabled: bool,
    },
    /// Sets an effect parameter.
    SetEffectParameter {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Effect to update.
        effect_id: EffectId,
        /// Parameter key.
        key: String,
        /// New value.
        value: ParameterValue,
    },
    /// Inserts or replaces a keyframe on an effect parameter.
    SetEffectKeyframe {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Effect to update.
        effect_id: EffectId,
        /// Parameter key.
        parameter: String,
        /// Source-relative keyframe frame.
        frame: Frame,
        /// Keyframe value.
        value: ParameterValue,
        /// Interpolation toward the next keyframe.
        interpolation: KeyframeInterpolation,
    },
    /// Removes one keyframe from an effect parameter.
    RemoveEffectKeyframe {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Effect to update.
        effect_id: EffectId,
        /// Parameter key.
        parameter: String,
        /// Source-relative keyframe frame.
        frame: Frame,
    },
    /// Removes every keyframe from an effect parameter.
    ClearEffectKeyframes {
        /// Track containing the clip.
        track_id: TrackId,
        /// Clip to update.
        clip_id: ClipId,
        /// Effect to update.
        effect_id: EffectId,
        /// Parameter key.
        parameter: String,
    },
    /// Adds a media asset to the project library.
    AddMediaAsset {
        /// Asset metadata.
        asset: MediaAsset,
    },
    /// Removes an unused media asset from the project library.
    RemoveMediaAsset {
        /// Asset to remove.
        asset_id: AssetId,
    },
}

fn effect_definition(effect: &EffectInstance) -> Result<EffectDefinition, CommandError> {
    let registry = EffectRegistry::with_builtins();
    registry
        .get(effect.effect_type())
        .cloned()
        .ok_or_else(|| EffectError::UnknownEffect(effect.effect_type().to_string()).into())
}

fn validate_effect(effect: &EffectInstance) -> Result<(), CommandError> {
    let definition = effect_definition(effect)?;
    effect.validate_against(&definition)?;
    Ok(())
}

fn ensure_track_accepts_asset(
    project: &Project,
    track_id: TrackId,
    asset: &MediaAsset,
) -> Result<(), CommandError> {
    let track = project
        .timeline()
        .track(track_id)
        .ok_or(TimelineError::TrackNotFound(track_id))?;
    let compatible = match track.kind() {
        TrackKind::Video => asset.kind().is_visual(),
        TrackKind::Audio => asset.kind() == MediaKind::Audio,
        TrackKind::Subtitle => false,
    };
    if compatible {
        Ok(())
    } else {
        Err(CommandError::IncompatibleTrack {
            media: asset.kind(),
            track: track.kind(),
        })
    }
}

/// Names of every command, used by the AI tool catalog and documentation.
pub const COMMAND_NAMES: &[&str] = &[
    "rename_project",
    "set_project_settings",
    "add_track",
    "remove_track",
    "rename_track",
    "move_track",
    "set_track_muted",
    "set_track_solo",
    "set_track_locked",
    "add_marker",
    "remove_marker",
    "move_marker",
    "rename_marker",
    "set_marker_color",
    "set_in_point",
    "set_out_point",
    "clear_in_out",
    "ripple_delete_range",
    "add_clip",
    "insert_clip",
    "remove_clip",
    "ripple_delete_clip",
    "duplicate_clip",
    "slip_clip",
    "slide_clip",
    "move_clip",
    "move_clip_to_track",
    "split_clip",
    "trim_clip",
    "roll_edit",
    "ripple_trim_clip",
    "add_transition",
    "remove_transition",
    "set_transition_duration",
    "rename_clip",
    "set_clip_enabled",
    "add_effect",
    "remove_effect",
    "set_effect_enabled",
    "set_effect_parameter",
    "set_effect_keyframe",
    "remove_effect_keyframe",
    "clear_effect_keyframes",
    "add_media_asset",
    "remove_media_asset",
];

impl Command {
    /// Returns the stable command name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::RenameProject { .. } => "rename_project",
            Self::SetProjectSettings { .. } => "set_project_settings",
            Self::AddTrack { .. } => "add_track",
            Self::RemoveTrack { .. } => "remove_track",
            Self::RenameTrack { .. } => "rename_track",
            Self::MoveTrack { .. } => "move_track",
            Self::SetTrackMuted { .. } => "set_track_muted",
            Self::SetTrackSolo { .. } => "set_track_solo",
            Self::SetTrackLocked { .. } => "set_track_locked",
            Self::AddMarker { .. } => "add_marker",
            Self::RemoveMarker { .. } => "remove_marker",
            Self::MoveMarker { .. } => "move_marker",
            Self::RenameMarker { .. } => "rename_marker",
            Self::SetMarkerColor { .. } => "set_marker_color",
            Self::SetInPoint { .. } => "set_in_point",
            Self::SetOutPoint { .. } => "set_out_point",
            Self::ClearInOut => "clear_in_out",
            Self::RippleDeleteRange { .. } => "ripple_delete_range",
            Self::AddClip { .. } => "add_clip",
            Self::InsertClip { .. } => "insert_clip",
            Self::RemoveClip { .. } => "remove_clip",
            Self::RippleDeleteClip { .. } => "ripple_delete_clip",
            Self::DuplicateClip { .. } => "duplicate_clip",
            Self::SlipClip { .. } => "slip_clip",
            Self::SlideClip { .. } => "slide_clip",
            Self::MoveClip { .. } => "move_clip",
            Self::MoveClipToTrack { .. } => "move_clip_to_track",
            Self::SplitClip { .. } => "split_clip",
            Self::TrimClip { .. } => "trim_clip",
            Self::RollEdit { .. } => "roll_edit",
            Self::RippleTrimClip { .. } => "ripple_trim_clip",
            Self::AddTransition { .. } => "add_transition",
            Self::RemoveTransition { .. } => "remove_transition",
            Self::SetTransitionDuration { .. } => "set_transition_duration",
            Self::RenameClip { .. } => "rename_clip",
            Self::SetClipEnabled { .. } => "set_clip_enabled",
            Self::AddEffect { .. } => "add_effect",
            Self::RemoveEffect { .. } => "remove_effect",
            Self::SetEffectEnabled { .. } => "set_effect_enabled",
            Self::SetEffectParameter { .. } => "set_effect_parameter",
            Self::SetEffectKeyframe { .. } => "set_effect_keyframe",
            Self::RemoveEffectKeyframe { .. } => "remove_effect_keyframe",
            Self::ClearEffectKeyframes { .. } => "clear_effect_keyframes",
            Self::AddMediaAsset { .. } => "add_media_asset",
            Self::RemoveMediaAsset { .. } => "remove_media_asset",
        }
    }

    /// Returns a short human-readable description.
    #[must_use]
    pub const fn description(&self) -> &'static str {
        match self {
            Self::RenameProject { .. } => "Rename the project.",
            Self::SetProjectSettings { .. } => "Replace project timing and raster settings.",
            Self::AddTrack { .. } => "Add a video, audio, or subtitle track.",
            Self::RemoveTrack { .. } => "Remove a track and all of its clips.",
            Self::RenameTrack { .. } => "Rename a track.",
            Self::MoveTrack { .. } => "Move a track in composite order.",
            Self::SetTrackMuted { .. } => "Mute or unmute a track.",
            Self::SetTrackSolo { .. } => "Solo or unsolo a track.",
            Self::SetTrackLocked { .. } => "Lock or unlock a track against edits.",
            Self::AddMarker { .. } => "Add a named marker to the timeline.",
            Self::RemoveMarker { .. } => "Remove a timeline marker.",
            Self::MoveMarker { .. } => "Move a timeline marker to another frame.",
            Self::RenameMarker { .. } => "Rename a timeline marker.",
            Self::SetMarkerColor { .. } => "Change a timeline marker colour.",
            Self::SetInPoint { .. } => "Set the timeline in point.",
            Self::SetOutPoint { .. } => "Set the timeline out point.",
            Self::ClearInOut => "Clear the timeline in and out points.",
            Self::RippleDeleteRange { .. } => {
                "Delete a frame range across unlocked tracks and close the gap."
            },
            Self::AddClip { .. } => "Add a media clip to a track.",
            Self::InsertClip { .. } => "Insert a copy of a clip template at a new start frame.",
            Self::RemoveClip { .. } => "Remove a clip from a track.",
            Self::RippleDeleteClip { .. } => {
                "Remove a clip and shift later clips left to close its duration."
            },
            Self::DuplicateClip { .. } => "Duplicate a clip at a new timeline start frame.",
            Self::SlipClip { .. } => {
                "Shift a clip's source offset without changing its timeline position."
            },
            Self::SlideClip { .. } => {
                "Slide a clip between its neighbours while preserving their continuity."
            },
            Self::MoveClip { .. } => "Move a clip to a new start frame on its track.",
            Self::MoveClipToTrack { .. } => "Move a clip to another track.",
            Self::SplitClip { .. } => "Split a clip at a frame.",
            Self::TrimClip { .. } => "Trim a clip to a new timeline range.",
            Self::RollEdit { .. } => "Move the shared edit point between two adjacent clips.",
            Self::RippleTrimClip { .. } => {
                "Trim a clip and shift later clips by the out-point change."
            },
            Self::AddTransition { .. } => {
                "Add a transition between two adjacent video or audio clips."
            },
            Self::RemoveTransition { .. } => "Remove a transition from a video or audio track.",
            Self::SetTransitionDuration { .. } => "Change a transition duration.",
            Self::RenameClip { .. } => "Rename a clip.",
            Self::SetClipEnabled { .. } => "Enable or disable a clip.",
            Self::AddEffect { .. } => "Add an effect instance to a clip.",
            Self::RemoveEffect { .. } => "Remove an effect instance from a clip.",
            Self::SetEffectEnabled { .. } => "Enable or disable an effect instance.",
            Self::SetEffectParameter { .. } => "Set a parameter on an effect instance.",
            Self::SetEffectKeyframe { .. } => {
                "Insert or replace a keyframe on an effect parameter."
            },
            Self::RemoveEffectKeyframe { .. } => "Remove one keyframe from an effect parameter.",
            Self::ClearEffectKeyframes { .. } => "Remove every keyframe from an effect parameter.",
            Self::AddMediaAsset { .. } => "Add a media asset to the project library.",
            Self::RemoveMediaAsset { .. } => "Remove an unused media asset from the library.",
        }
    }

    /// Applies this command to a project.
    pub fn apply(&self, project: &mut Project) -> Result<CommandResult, CommandError> {
        match self {
            Self::RenameProject { name } => {
                project.rename(name.clone())?;
                Ok(CommandResult::new(format!("Renamed project to {name:?}")))
            },
            Self::SetProjectSettings { settings } => {
                project.set_settings(*settings)?;
                Ok(CommandResult::new("Updated project settings"))
            },
            Self::AddTrack { name, kind } => {
                let track_id = project.timeline_mut().add_track(name.clone(), *kind)?;
                Ok(
                    CommandResult::new(format!("Added {} track {name:?}", kind.label()))
                        .created(EntityRef::Track(track_id)),
                )
            },
            Self::RemoveTrack { track_id } => {
                let track = project.timeline_mut().remove_track(*track_id)?;
                Ok(CommandResult::new(format!(
                    "Removed track {:?} with {} clips",
                    track.name(),
                    track.clips().len()
                ))
                .removed(EntityRef::Track(*track_id)))
            },
            Self::RenameTrack { track_id, name } => {
                project
                    .timeline_mut()
                    .rename_track(*track_id, name.clone())?;
                Ok(CommandResult::new(format!("Renamed track to {name:?}")))
            },
            Self::MoveTrack {
                track_id,
                new_index,
            } => {
                project.timeline_mut().move_track(*track_id, *new_index)?;
                Ok(CommandResult::new(format!(
                    "Moved track to index {new_index}"
                )))
            },
            Self::SetTrackMuted { track_id, muted } => {
                project.timeline_mut().set_track_muted(*track_id, *muted)?;
                let state = if *muted { "muted" } else { "unmuted" };
                Ok(CommandResult::new(format!("Track {state}")))
            },
            Self::SetTrackSolo { track_id, solo } => {
                project.timeline_mut().set_track_solo(*track_id, *solo)?;
                let state = if *solo { "soloed" } else { "unsoloed" };
                Ok(CommandResult::new(format!("Track {state}")))
            },
            Self::SetTrackLocked { track_id, locked } => {
                project
                    .timeline_mut()
                    .set_track_locked(*track_id, *locked)?;
                let state = if *locked { "locked" } else { "unlocked" };
                Ok(CommandResult::new(format!("Track {state}")))
            },
            Self::AddMarker { frame, name, color } => {
                let marker = Marker::new(*frame, name.clone(), *color)?;
                let marker_id = project.timeline_mut().add_marker(marker)?;
                Ok(
                    CommandResult::new(format!("Added marker {name:?} at frame {}", frame.get()))
                        .created(EntityRef::Marker(marker_id)),
                )
            },
            Self::RemoveMarker { marker_id } => {
                let marker = project.timeline_mut().remove_marker(*marker_id)?;
                Ok(
                    CommandResult::new(format!("Removed marker {:?}", marker.name()))
                        .removed(EntityRef::Marker(*marker_id)),
                )
            },
            Self::MoveMarker { marker_id, frame } => {
                project.timeline_mut().move_marker(*marker_id, *frame)?;
                Ok(CommandResult::new(format!(
                    "Moved marker to frame {}",
                    frame.get()
                )))
            },
            Self::RenameMarker { marker_id, name } => {
                project
                    .timeline_mut()
                    .rename_marker(*marker_id, name.clone())?;
                Ok(CommandResult::new(format!("Renamed marker to {name:?}")))
            },
            Self::SetMarkerColor { marker_id, color } => {
                project
                    .timeline_mut()
                    .set_marker_color(*marker_id, *color)?;
                Ok(CommandResult::new(format!(
                    "Set marker colour to {}",
                    color.label()
                )))
            },
            Self::SetInPoint { frame } => {
                project.timeline_mut().set_in_point(*frame)?;
                Ok(CommandResult::new(format!(
                    "Set in point at frame {}",
                    frame.get()
                )))
            },
            Self::SetOutPoint { frame } => {
                project.timeline_mut().set_out_point(*frame)?;
                Ok(CommandResult::new(format!(
                    "Set out point at frame {}",
                    frame.get()
                )))
            },
            Self::ClearInOut => {
                project.timeline_mut().clear_in_out();
                Ok(CommandResult::new("Cleared in and out points"))
            },
            Self::RippleDeleteRange { start, end } => {
                let affected = project.timeline_mut().ripple_delete_range(*start, *end)?;
                Ok(CommandResult::new(format!(
                    "Ripple-deleted range {}..{} and changed {} clips",
                    start.get(),
                    end.get(),
                    affected.len()
                )))
            },
            Self::AddClip {
                track_id,
                asset_id,
                name,
                start,
                duration,
                source_start,
            } => {
                let asset = project
                    .media()
                    .get(*asset_id)
                    .ok_or(CommandError::AssetNotFound(*asset_id))?;
                ensure_track_accepts_asset(project, *track_id, asset)?;
                let requested_end = source_start.saturating_add(*duration);
                if let Some(available) = asset.duration()
                    && requested_end > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested: requested_end,
                        available,
                    });
                }
                let clip = Clip::new(
                    *asset_id,
                    name.clone(),
                    TimeRange::new(*start, *duration),
                    *source_start,
                )?;
                let clip_id = project.timeline_mut().add_clip(*track_id, clip)?;
                Ok(CommandResult::new(format!("Added clip {name:?}"))
                    .created(EntityRef::Clip(clip_id)))
            },
            Self::InsertClip {
                track_id,
                clip,
                new_start,
            } => {
                let asset = project
                    .media()
                    .get(clip.asset_id())
                    .ok_or(CommandError::AssetNotFound(clip.asset_id()))?;
                ensure_track_accepts_asset(project, *track_id, asset)?;
                let requested_end = clip.source_start().saturating_add(clip.range().duration());
                if let Some(available) = asset.duration()
                    && requested_end > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested: requested_end,
                        available,
                    });
                }
                let duplicate = clip.duplicate_at(*new_start, clip.name())?;
                let clip_id = project.timeline_mut().add_clip(*track_id, duplicate)?;
                Ok(
                    CommandResult::new(format!("Inserted clip {:?}", clip.name()))
                        .created(EntityRef::Clip(clip_id)),
                )
            },
            Self::RemoveClip { track_id, clip_id } => {
                let clip = project.timeline_mut().remove_clip(*track_id, *clip_id)?;
                Ok(
                    CommandResult::new(format!("Removed clip {:?}", clip.name()))
                        .removed(EntityRef::Clip(*clip_id)),
                )
            },
            Self::RippleDeleteClip { track_id, clip_id } => {
                let clip = project
                    .timeline_mut()
                    .ripple_delete_clip(*track_id, *clip_id)?;
                Ok(
                    CommandResult::new(format!("Ripple-deleted clip {:?}", clip.name()))
                        .removed(EntityRef::Clip(*clip_id)),
                )
            },
            Self::DuplicateClip {
                track_id,
                clip_id,
                new_start,
            } => {
                let duplicate = project
                    .timeline_mut()
                    .duplicate_clip(*track_id, *clip_id, *new_start)?;
                Ok(
                    CommandResult::new(format!("Duplicated clip at frame {}", new_start.get()))
                        .created(EntityRef::Clip(duplicate)),
                )
            },
            Self::SlipClip {
                track_id,
                clip_id,
                delta,
            } => {
                let clip = project
                    .timeline()
                    .clip(*track_id, *clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?;
                let asset = project
                    .media()
                    .get(clip.asset_id())
                    .ok_or(CommandError::AssetNotFound(clip.asset_id()))?;
                let target = i128::from(clip.source_start().get()) + i128::from(*delta);
                if target < 0 {
                    let shortfall = u64::try_from(-target).unwrap_or(u64::MAX);
                    return Err(CommandError::SourceRangeUnderflow {
                        shortfall: Frame::new(shortfall),
                    });
                }
                let new_source_start = u64::try_from(target).map_err(|_| {
                    CommandError::Invalid("slip offset exceeds the frame range".to_owned())
                })?;
                let new_source_start = Frame::new(new_source_start);
                let requested = new_source_start
                    .get()
                    .checked_add(clip.range().duration().get())
                    .map(Frame::new)
                    .ok_or_else(|| {
                        CommandError::Invalid(
                            "slip source range exceeds the frame range".to_owned(),
                        )
                    })?;
                if let Some(available) = asset.duration()
                    && requested > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested,
                        available,
                    });
                }
                project
                    .timeline_mut()
                    .slip_clip(*track_id, *clip_id, new_source_start)?;
                Ok(CommandResult::new(format!(
                    "Slipped clip source to frame {}",
                    new_source_start.get()
                )))
            },
            Self::SlideClip {
                track_id,
                clip_id,
                delta,
            } => {
                let timeline = project.timeline();
                let track = timeline
                    .track(*track_id)
                    .ok_or(TimelineError::TrackNotFound(*track_id))?;
                let index = track
                    .clips()
                    .iter()
                    .position(|clip| clip.id() == *clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?;
                let (Some(previous), Some(next)) = (
                    index
                        .checked_sub(1)
                        .and_then(|index| track.clips().get(index)),
                    track.clips().get(index + 1),
                ) else {
                    return Err(TimelineError::SlideNeedsNeighbors(*clip_id).into());
                };
                let clip = track
                    .clip(*clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?;
                if previous.range().end() != clip.range().start()
                    || next.range().start() != clip.range().end()
                {
                    return Err(TimelineError::SlideNeedsNeighbors(*clip_id).into());
                }
                let delta_frames = i128::from(*delta);
                let new_clip_start = i128::from(clip.range().start().get()) + delta_frames;
                let new_previous_end = i128::from(previous.range().end().get()) + delta_frames;
                let new_next_start = i128::from(next.range().start().get()) + delta_frames;
                let new_next_source = i128::from(next.source_start().get()) + delta_frames;
                if new_clip_start < 0
                    || new_previous_end <= i128::from(previous.range().start().get())
                    || new_next_start >= i128::from(next.range().end().get())
                {
                    return Err(TimelineError::EmptyClip.into());
                }
                if new_next_source < 0 {
                    let shortfall = u64::try_from(-new_next_source).unwrap_or(u64::MAX);
                    return Err(CommandError::SourceRangeUnderflow {
                        shortfall: Frame::new(shortfall),
                    });
                }
                let new_previous_end =
                    Frame::new(u64::try_from(new_previous_end).map_err(|_| {
                        CommandError::Invalid("slide exceeds the frame range".to_owned())
                    })?);
                let new_next_start = Frame::new(u64::try_from(new_next_start).map_err(|_| {
                    CommandError::Invalid("slide exceeds the frame range".to_owned())
                })?);
                let new_next_source = Frame::new(u64::try_from(new_next_source).map_err(|_| {
                    CommandError::Invalid("slide exceeds the frame range".to_owned())
                })?);
                let previous_source_end = previous
                    .source_start()
                    .saturating_add(new_previous_end.saturating_sub(previous.range().start()));
                let previous_asset = project
                    .media()
                    .get(previous.asset_id())
                    .ok_or(CommandError::AssetNotFound(previous.asset_id()))?;
                if let Some(available) = previous_asset.duration()
                    && previous_source_end > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested: previous_source_end,
                        available,
                    });
                }
                let next_duration = next.range().end().saturating_sub(new_next_start);
                let next_source_end = new_next_source.saturating_add(next_duration);
                let next_asset = project
                    .media()
                    .get(next.asset_id())
                    .ok_or(CommandError::AssetNotFound(next.asset_id()))?;
                if let Some(available) = next_asset.duration()
                    && next_source_end > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested: next_source_end,
                        available,
                    });
                }
                project
                    .timeline_mut()
                    .slide_clip(*track_id, *clip_id, *delta)?;
                Ok(CommandResult::new(format!("Slid clip by {delta} frame(s)")))
            },
            Self::MoveClip {
                track_id,
                clip_id,
                new_start,
            } => {
                project
                    .timeline_mut()
                    .move_clip(*track_id, *clip_id, *new_start)?;
                Ok(CommandResult::new(format!(
                    "Moved clip to frame {}",
                    new_start.get()
                )))
            },
            Self::MoveClipToTrack {
                from_track,
                clip_id,
                to_track,
                new_start,
            } => {
                let clip = project
                    .timeline()
                    .clip(*from_track, *clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?;
                let asset = project
                    .media()
                    .get(clip.asset_id())
                    .ok_or(CommandError::AssetNotFound(clip.asset_id()))?;
                ensure_track_accepts_asset(project, *to_track, asset)?;
                project.timeline_mut().move_clip_to_track(
                    *from_track,
                    *clip_id,
                    *to_track,
                    *new_start,
                )?;
                Ok(CommandResult::new(format!(
                    "Moved clip to frame {} on another track",
                    new_start.get()
                )))
            },
            Self::SplitClip {
                track_id,
                clip_id,
                at,
            } => {
                let (first, second) = project
                    .timeline_mut()
                    .split_clip(*track_id, *clip_id, *at)?;
                Ok(
                    CommandResult::new(format!("Split clip at frame {}", at.get()))
                        .created(EntityRef::Clip(second))
                        .created(EntityRef::Clip(first)),
                )
            },
            Self::TrimClip {
                track_id,
                clip_id,
                new_start,
                new_end,
            } => {
                let clip = project
                    .timeline()
                    .clip(*track_id, *clip_id)
                    .ok_or_else(|| CommandError::Invalid("clip not found".to_owned()))?;
                let asset = project
                    .media()
                    .get(clip.asset_id())
                    .ok_or(CommandError::AssetNotFound(clip.asset_id()))?;
                let old_start = clip.range().start();
                let source_start = if *new_start >= old_start {
                    clip.source_start()
                        .saturating_add(new_start.saturating_sub(old_start))
                } else {
                    let back = old_start.saturating_sub(*new_start);
                    if back > clip.source_start() {
                        return Err(CommandError::SourceRangeUnderflow {
                            shortfall: back.saturating_sub(clip.source_start()),
                        });
                    }
                    clip.source_start().saturating_sub(back)
                };
                let requested = source_start.saturating_add(new_end.saturating_sub(*new_start));
                if let Some(available) = asset.duration()
                    && requested > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested,
                        available,
                    });
                }
                project
                    .timeline_mut()
                    .trim_clip(*track_id, *clip_id, *new_start, *new_end)?;
                Ok(CommandResult::new(format!(
                    "Trimmed clip to {}..{}",
                    new_start.get(),
                    new_end.get()
                )))
            },
            Self::RollEdit {
                track_id,
                left_clip_id,
                right_clip_id,
                at,
            } => {
                let (
                    left_asset_id,
                    left_start,
                    left_source_start,
                    boundary,
                    right_start,
                    right_end,
                    right_source_start,
                    right_asset_id,
                ) = {
                    let timeline = project.timeline();
                    let left = timeline
                        .clip(*track_id, *left_clip_id)
                        .ok_or(TimelineError::ClipNotFound(*left_clip_id))?;
                    let right = timeline
                        .clip(*track_id, *right_clip_id)
                        .ok_or(TimelineError::ClipNotFound(*right_clip_id))?;
                    (
                        left.asset_id(),
                        left.range().start(),
                        left.source_start(),
                        left.range().end(),
                        right.range().start(),
                        right.range().end(),
                        right.source_start(),
                        right.asset_id(),
                    )
                };
                if boundary != right_start {
                    return Err(TimelineError::ClipsNotAdjacent {
                        left: *left_clip_id,
                        right: *right_clip_id,
                    }
                    .into());
                }
                if *at <= left_start || *at >= right_end {
                    return Err(TimelineError::InvalidRoll {
                        at: *at,
                        start: left_start,
                        end: right_end,
                    }
                    .into());
                }
                let left_asset = project
                    .media()
                    .get(left_asset_id)
                    .ok_or(CommandError::AssetNotFound(left_asset_id))?;
                let left_source_end =
                    left_source_start.saturating_add(at.saturating_sub(left_start));
                if let Some(available) = left_asset.duration()
                    && left_source_end > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested: left_source_end,
                        available,
                    });
                }
                let delta = i128::from(at.get()) - i128::from(boundary.get());
                let right_source = i128::from(right_source_start.get()) + delta;
                if right_source < 0 {
                    let shortfall = u64::try_from(-right_source).unwrap_or(u64::MAX);
                    return Err(CommandError::SourceRangeUnderflow {
                        shortfall: Frame::new(shortfall),
                    });
                }
                let right_source = Frame::new(u64::try_from(right_source).map_err(|_| {
                    CommandError::Invalid("roll source offset exceeds the frame range".to_owned())
                })?);
                let right_duration = right_end.saturating_sub(*at);
                let right_source_end = right_source.saturating_add(right_duration);
                let right_asset = project
                    .media()
                    .get(right_asset_id)
                    .ok_or(CommandError::AssetNotFound(right_asset_id))?;
                if let Some(available) = right_asset.duration()
                    && right_source_end > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested: right_source_end,
                        available,
                    });
                }
                project
                    .timeline_mut()
                    .roll_edit(*track_id, *left_clip_id, *right_clip_id, *at)?;
                Ok(CommandResult::new(format!(
                    "Rolled edit point to frame {}",
                    at.get()
                )))
            },
            Self::RippleTrimClip {
                track_id,
                clip_id,
                new_start,
                new_end,
            } => {
                let clip = project
                    .timeline()
                    .clip(*track_id, *clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?;
                let asset = project
                    .media()
                    .get(clip.asset_id())
                    .ok_or(CommandError::AssetNotFound(clip.asset_id()))?;
                let old_start = clip.range().start();
                let source_start = if *new_start >= old_start {
                    clip.source_start()
                        .saturating_add(new_start.saturating_sub(old_start))
                } else {
                    let back = old_start.saturating_sub(*new_start);
                    if back > clip.source_start() {
                        return Err(CommandError::SourceRangeUnderflow {
                            shortfall: back.saturating_sub(clip.source_start()),
                        });
                    }
                    clip.source_start().saturating_sub(back)
                };
                let requested = source_start.saturating_add(new_end.saturating_sub(*new_start));
                if let Some(available) = asset.duration()
                    && requested > available
                {
                    return Err(CommandError::SourceRangeExceeded {
                        requested,
                        available,
                    });
                }
                let affected = project
                    .timeline_mut()
                    .ripple_trim_clip(*track_id, *clip_id, *new_start, *new_end)?;
                Ok(CommandResult::new(format!(
                    "Ripple-trimmed clip to {}..{} and shifted {} clips",
                    new_start.get(),
                    new_end.get(),
                    affected.len().saturating_sub(1)
                )))
            },
            Self::AddTransition {
                track_id,
                left_clip_id,
                right_clip_id,
                duration,
                kind,
            } => {
                let transition_id = project.timeline_mut().add_transition(
                    *track_id,
                    *left_clip_id,
                    *right_clip_id,
                    *duration,
                    *kind,
                )?;
                Ok(CommandResult::new(format!(
                    "Added {} over {} frames",
                    kind.label(),
                    duration.get()
                ))
                .created(EntityRef::Transition(transition_id)))
            },
            Self::RemoveTransition {
                track_id,
                transition_id,
            } => {
                project
                    .timeline_mut()
                    .remove_transition(*track_id, *transition_id)?;
                Ok(CommandResult::new("Removed transition")
                    .removed(EntityRef::Transition(*transition_id)))
            },
            Self::SetTransitionDuration {
                track_id,
                transition_id,
                duration,
            } => {
                project.timeline_mut().set_transition_duration(
                    *track_id,
                    *transition_id,
                    *duration,
                )?;
                Ok(CommandResult::new(format!(
                    "Set transition duration to {} frames",
                    duration.get()
                )))
            },
            Self::RenameClip {
                track_id,
                clip_id,
                name,
            } => {
                project
                    .timeline_mut()
                    .rename_clip(*track_id, *clip_id, name.clone())?;
                Ok(CommandResult::new(format!("Renamed clip to {name:?}")))
            },
            Self::SetClipEnabled {
                track_id,
                clip_id,
                enabled,
            } => {
                project
                    .timeline_mut()
                    .set_clip_enabled(*track_id, *clip_id, *enabled)?;
                let state = if *enabled { "enabled" } else { "disabled" };
                Ok(CommandResult::new(format!("Clip {state}")))
            },
            Self::AddEffect {
                track_id,
                clip_id,
                effect,
            } => {
                validate_effect(effect)?;
                let effect_id =
                    project
                        .timeline_mut()
                        .add_effect(*track_id, *clip_id, effect.clone())?;
                Ok(
                    CommandResult::new(format!("Added effect {}", effect.effect_type()))
                        .created(EntityRef::Effect(effect_id)),
                )
            },
            Self::RemoveEffect {
                track_id,
                clip_id,
                effect_id,
            } => {
                project
                    .timeline_mut()
                    .remove_effect(*track_id, *clip_id, *effect_id)?;
                Ok(CommandResult::new("Removed effect").removed(EntityRef::Effect(*effect_id)))
            },
            Self::SetEffectEnabled {
                track_id,
                clip_id,
                effect_id,
                enabled,
            } => {
                project
                    .timeline_mut()
                    .set_effect_enabled(*track_id, *clip_id, *effect_id, *enabled)?;
                let state = if *enabled { "enabled" } else { "disabled" };
                Ok(CommandResult::new(format!("Effect {state}")))
            },
            Self::SetEffectParameter {
                track_id,
                clip_id,
                effect_id,
                key,
                value,
            } => {
                project.timeline_mut().set_effect_parameter(
                    *track_id,
                    *clip_id,
                    *effect_id,
                    key.clone(),
                    value.clone(),
                )?;
                Ok(CommandResult::new(format!("Set effect parameter {key:?}")))
            },
            Self::SetEffectKeyframe {
                track_id,
                clip_id,
                effect_id,
                parameter,
                frame,
                value,
                interpolation,
            } => {
                let (mut effect, source_start, source_end) = {
                    let clip = project
                        .timeline()
                        .clip(*track_id, *clip_id)
                        .ok_or(TimelineError::ClipNotFound(*clip_id))?;
                    let effect = clip
                        .effect(*effect_id)
                        .ok_or(TimelineError::EffectNotFound(*effect_id))?
                        .clone();
                    (effect, clip.source_start(), clip.source_end())
                };
                if *frame < source_start || *frame >= source_end {
                    return Err(CommandError::Invalid(format!(
                        "keyframe frame {} is outside clip source range {}..{}",
                        frame.get(),
                        source_start.get(),
                        source_end.get()
                    )));
                }
                let definition = effect_definition(&effect)?;
                effect.set_keyframe(
                    &definition,
                    parameter,
                    Keyframe::new(*frame, value.clone()).with_interpolation(*interpolation),
                )?;
                validate_effect(&effect)?;
                project
                    .timeline_mut()
                    .set_effect(*track_id, *clip_id, effect)?;
                Ok(CommandResult::new(format!(
                    "Set keyframe at frame {} for {parameter:?}",
                    frame.get()
                )))
            },
            Self::RemoveEffectKeyframe {
                track_id,
                clip_id,
                effect_id,
                parameter,
                frame,
            } => {
                let mut effect = project
                    .timeline()
                    .clip(*track_id, *clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?
                    .effect(*effect_id)
                    .ok_or(TimelineError::EffectNotFound(*effect_id))?
                    .clone();
                effect.remove_keyframe(parameter, *frame)?;
                project
                    .timeline_mut()
                    .set_effect(*track_id, *clip_id, effect)?;
                Ok(CommandResult::new(format!(
                    "Removed keyframe at frame {} for {parameter:?}",
                    frame.get()
                )))
            },
            Self::ClearEffectKeyframes {
                track_id,
                clip_id,
                effect_id,
                parameter,
            } => {
                let mut effect = project
                    .timeline()
                    .clip(*track_id, *clip_id)
                    .ok_or(TimelineError::ClipNotFound(*clip_id))?
                    .effect(*effect_id)
                    .ok_or(TimelineError::EffectNotFound(*effect_id))?
                    .clone();
                if !effect.clear_keyframes(parameter) {
                    return Err(CommandError::Invalid(format!(
                        "no keyframes for parameter {parameter:?}"
                    )));
                }
                project
                    .timeline_mut()
                    .set_effect(*track_id, *clip_id, effect)?;
                Ok(CommandResult::new(format!(
                    "Cleared keyframes for {parameter:?}"
                )))
            },
            Self::AddMediaAsset { asset } => {
                let asset_id = asset.id();
                project.add_asset(asset.clone())?;
                Ok(
                    CommandResult::new(format!("Added media {:?}", asset.name()))
                        .created(EntityRef::Asset(asset_id)),
                )
            },
            Self::RemoveMediaAsset { asset_id } => {
                let in_use = project
                    .timeline()
                    .tracks()
                    .iter()
                    .flat_map(|track| track.clips())
                    .any(|clip| clip.asset_id() == *asset_id);
                if in_use {
                    return Err(CommandError::AssetInUse(*asset_id));
                }
                project.remove_asset(*asset_id)?;
                Ok(CommandResult::new("Removed media asset").removed(EntityRef::Asset(*asset_id)))
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_names_are_unique_and_non_empty() {
        let mut names = std::collections::HashSet::new();
        for name in COMMAND_NAMES {
            assert!(!name.is_empty());
            assert!(names.insert(*name), "duplicate command name {name}");
        }
    }

    #[test]
    fn commands_round_trip_through_json() {
        let command = Command::RenameProject {
            name: "New name".to_owned(),
        };
        let json = serde_json::to_string(&command).expect("serialize");
        assert!(json.contains("\"command\":\"rename_project\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(command, decoded);
    }

    #[test]
    fn insert_clip_round_trips_through_json() {
        let clip = Clip::new(
            AssetId::new(),
            "template",
            TimeRange::new(Frame::ZERO, Frame::new(30)),
            Frame::new(5),
        )
        .expect("clip");
        let command = Command::InsertClip {
            track_id: TrackId::new(),
            clip,
            new_start: Frame::new(60),
        };
        let json = serde_json::to_string(&command).expect("serialize");
        assert!(json.contains("\"command\":\"insert_clip\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(command, decoded);
    }

    #[test]
    fn range_commands_round_trip_through_json() {
        let command = Command::RippleDeleteRange {
            start: Frame::new(10),
            end: Frame::new(40),
        };
        let json = serde_json::to_string(&command).expect("serialize");
        assert!(json.contains("\"command\":\"ripple_delete_range\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(command, decoded);
        assert_eq!(Command::ClearInOut.name(), "clear_in_out");
    }

    #[test]
    fn roll_and_ripple_trim_commands_round_trip_through_json() {
        let roll = Command::RollEdit {
            track_id: TrackId::new(),
            left_clip_id: ClipId::new(),
            right_clip_id: ClipId::new(),
            at: Frame::new(30),
        };
        let json = serde_json::to_string(&roll).expect("serialize roll");
        assert!(json.contains("\"command\":\"roll_edit\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize roll");
        assert_eq!(roll, decoded);

        let trim = Command::RippleTrimClip {
            track_id: TrackId::new(),
            clip_id: ClipId::new(),
            new_start: Frame::new(10),
            new_end: Frame::new(40),
        };
        let json = serde_json::to_string(&trim).expect("serialize trim");
        assert!(json.contains("\"command\":\"ripple_trim_clip\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize trim");
        assert_eq!(trim, decoded);

        let slide = Command::SlideClip {
            track_id: TrackId::new(),
            clip_id: ClipId::new(),
            delta: -3,
        };
        let json = serde_json::to_string(&slide).expect("serialize slide");
        assert!(json.contains("\"command\":\"slide_clip\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize slide");
        assert_eq!(slide, decoded);
    }

    #[test]
    fn transition_commands_round_trip_through_json() {
        let add = Command::AddTransition {
            track_id: TrackId::new(),
            left_clip_id: ClipId::new(),
            right_clip_id: ClipId::new(),
            duration: Frame::new(12),
            kind: TransitionKind::CrossDissolve,
        };
        let json = serde_json::to_string(&add).expect("serialize add");
        assert!(json.contains("\"command\":\"add_transition\""));
        assert!(json.contains("\"kind\":\"cross_dissolve\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize add");
        assert_eq!(add, decoded);

        let audio_add = Command::AddTransition {
            track_id: TrackId::new(),
            left_clip_id: ClipId::new(),
            right_clip_id: ClipId::new(),
            duration: Frame::new(12),
            kind: TransitionKind::AudioCrossfade,
        };
        let json = serde_json::to_string(&audio_add).expect("serialize audio add");
        assert!(json.contains("\"kind\":\"audio_crossfade\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize audio add");
        assert_eq!(audio_add, decoded);

        let resize = Command::SetTransitionDuration {
            track_id: TrackId::new(),
            transition_id: TransitionId::new(),
            duration: Frame::new(8),
        };
        let json = serde_json::to_string(&resize).expect("serialize resize");
        assert!(json.contains("\"command\":\"set_transition_duration\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize resize");
        assert_eq!(resize, decoded);

        let remove = Command::RemoveTransition {
            track_id: TrackId::new(),
            transition_id: TransitionId::new(),
        };
        let json = serde_json::to_string(&remove).expect("serialize remove");
        assert!(json.contains("\"command\":\"remove_transition\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize remove");
        assert_eq!(remove, decoded);
    }

    #[test]
    fn keyframe_commands_round_trip_through_json() {
        let set = Command::SetEffectKeyframe {
            track_id: TrackId::new(),
            clip_id: ClipId::new(),
            effect_id: EffectId::new(),
            parameter: "amount".to_owned(),
            frame: Frame::new(12),
            value: ParameterValue::Float(0.5),
            interpolation: KeyframeInterpolation::Ease,
        };
        let json = serde_json::to_string(&set).expect("serialize set");
        assert!(json.contains("\"command\":\"set_effect_keyframe\""));
        assert!(json.contains("\"interpolation\":\"ease\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize set");
        assert_eq!(set, decoded);

        let remove = Command::RemoveEffectKeyframe {
            track_id: TrackId::new(),
            clip_id: ClipId::new(),
            effect_id: EffectId::new(),
            parameter: "amount".to_owned(),
            frame: Frame::new(12),
        };
        let json = serde_json::to_string(&remove).expect("serialize remove");
        assert!(json.contains("\"command\":\"remove_effect_keyframe\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize remove");
        assert_eq!(remove, decoded);
    }

    #[test]
    fn track_state_commands_round_trip_through_json() {
        let solo = Command::SetTrackSolo {
            track_id: TrackId::new(),
            solo: true,
        };
        let json = serde_json::to_string(&solo).expect("serialize solo");
        assert!(json.contains("\"command\":\"set_track_solo\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize solo");
        assert_eq!(solo, decoded);

        let move_track = Command::MoveTrack {
            track_id: TrackId::new(),
            new_index: 1,
        };
        let json = serde_json::to_string(&move_track).expect("serialize move");
        assert!(json.contains("\"command\":\"move_track\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize move");
        assert_eq!(move_track, decoded);
    }

    #[test]
    fn marker_commands_round_trip_through_json() {
        let command = Command::AddMarker {
            frame: Frame::new(45),
            name: "Intro".to_owned(),
            color: MarkerColor::Green,
        };
        let json = serde_json::to_string(&command).expect("serialize");
        assert!(json.contains("\"command\":\"add_marker\""));
        assert!(json.contains("\"color\":\"green\""));
        let decoded: Command = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(command, decoded);
    }
}
