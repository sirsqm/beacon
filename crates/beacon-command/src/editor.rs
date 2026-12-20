//! Editor session with command execution and undo/redo.

use std::collections::VecDeque;

use beacon_project::Project;
use serde::{Deserialize, Serialize};

use crate::command::Command;
use crate::error::CommandError;
use crate::result::{CommandBatchResult, CommandResult};

/// Maximum number of project snapshots retained for undo.
pub const MAX_UNDO_DEPTH: usize = 128;

/// A label for one undo or redo entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    summary: String,
    commands: usize,
}

impl HistoryEntry {
    fn new(summary: String, commands: usize) -> Self {
        Self { summary, commands }
    }

    /// Returns the human-readable command summary.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// Returns the number of commands in this history entry.
    #[must_use]
    pub const fn commands(&self) -> usize {
        self.commands
    }
}

/// A snapshot of the editor's undo and redo stacks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorHistory {
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}

impl EditorHistory {
    /// Returns undo entries from oldest to newest.
    #[must_use]
    pub fn undo(&self) -> &[HistoryEntry] {
        &self.undo
    }

    /// Returns redo entries from oldest to newest.
    #[must_use]
    pub fn redo(&self) -> &[HistoryEntry] {
        &self.redo
    }

    /// Returns `true` when both stacks are empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }
}

#[derive(Clone, Debug)]
struct HistorySnapshot {
    project: Project,
    entry: HistoryEntry,
}

/// An editing session around a project document.
///
/// Undo is snapshot-based. This favours correctness and simple invariants while
/// projects are small; the command boundary allows a more compact inverse
/// history to be introduced later without changing callers.
#[derive(Debug)]
pub struct Editor {
    project: Project,
    undo: VecDeque<HistorySnapshot>,
    redo: VecDeque<HistorySnapshot>,
    revision: u64,
    dirty: bool,
}

impl Editor {
    /// Creates an editor session for a project.
    #[must_use]
    pub fn new(project: Project) -> Self {
        Self {
            project,
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            revision: 0,
            dirty: false,
        }
    }

    /// Returns the current project.
    #[must_use]
    pub const fn project(&self) -> &Project {
        &self.project
    }

    /// Applies a command, recording an undo snapshot on success.
    pub fn execute(&mut self, command: &Command) -> Result<CommandResult, CommandError> {
        let snapshot = self.project.clone();
        match command.apply(&mut self.project) {
            Ok(result) => {
                self.project.timeline_mut().prune_invalid_transitions();
                self.push_undo(HistorySnapshot {
                    project: snapshot,
                    entry: HistoryEntry::new(result.summary.clone(), 1),
                });
                self.redo.clear();
                self.revision = self.revision.saturating_add(1);
                self.dirty = true;
                Ok(result)
            },
            Err(error) => {
                // Commands are intended to be atomic; restoring the snapshot
                // makes that guarantee hold even if a future command mutates
                // before discovering an error.
                self.project = snapshot;
                Err(error)
            },
        }
    }

    /// Applies several commands as one atomic undoable edit.
    ///
    /// If any command fails, the project returns to its state before the first
    /// command and no history entry is recorded.
    pub fn execute_group(
        &mut self,
        commands: &[Command],
    ) -> Result<CommandBatchResult, CommandError> {
        if commands.is_empty() {
            return Err(CommandError::Invalid(
                "command group must not be empty".to_owned(),
            ));
        }
        let snapshot = self.project.clone();
        let mut results = Vec::with_capacity(commands.len());
        for (index, command) in commands.iter().enumerate() {
            match command.apply(&mut self.project) {
                Ok(result) => {
                    self.project.timeline_mut().prune_invalid_transitions();
                    results.push(result);
                },
                Err(error) => {
                    self.project = snapshot;
                    return Err(CommandError::GroupFailed {
                        index,
                        source: Box::new(error),
                    });
                },
            }
        }
        let result = CommandBatchResult::from_results(results);
        self.push_undo(HistorySnapshot {
            project: snapshot,
            entry: HistoryEntry::new(result.summary.clone(), commands.len()),
        });
        self.redo.clear();
        self.revision = self.revision.saturating_add(1);
        self.dirty = true;
        Ok(result)
    }

    /// Undoes the most recent command.
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop_back() else {
            return false;
        };
        let current = HistorySnapshot {
            project: std::mem::replace(&mut self.project, snapshot.project),
            entry: snapshot.entry,
        };
        self.redo.push_back(current);
        self.revision = self.revision.saturating_add(1);
        self.dirty = true;
        true
    }

    /// Redoes the most recently undone command.
    pub fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo.pop_back() else {
            return false;
        };
        let current = HistorySnapshot {
            project: std::mem::replace(&mut self.project, snapshot.project),
            entry: snapshot.entry,
        };
        self.push_undo(current);
        self.revision = self.revision.saturating_add(1);
        self.dirty = true;
        true
    }

    /// Undoes until the undo stack has `depth` entries.
    ///
    /// Returns the number of undone steps.
    pub fn undo_to_depth(&mut self, depth: usize) -> usize {
        let mut steps = 0;
        while self.undo.len() > depth && self.undo() {
            steps += 1;
        }
        steps
    }

    /// Redoes until the redo stack has `depth` entries.
    ///
    /// Returns the number of redone steps.
    pub fn redo_to_depth(&mut self, depth: usize) -> usize {
        let mut steps = 0;
        while self.redo.len() > depth && self.redo() {
            steps += 1;
        }
        steps
    }

    /// Returns the undo and redo stacks with command summaries.
    #[must_use]
    pub fn history(&self) -> EditorHistory {
        EditorHistory {
            undo: self
                .undo
                .iter()
                .map(|snapshot| snapshot.entry.clone())
                .collect(),
            redo: self
                .redo
                .iter()
                .map(|snapshot| snapshot.entry.clone())
                .collect(),
        }
    }

    /// Returns the next undo summary.
    #[must_use]
    pub fn undo_summary(&self) -> Option<&str> {
        self.undo.back().map(|snapshot| snapshot.entry.summary())
    }

    /// Returns the next redo summary.
    #[must_use]
    pub fn redo_summary(&self) -> Option<&str> {
        self.redo.back().map(|snapshot| snapshot.entry.summary())
    }

    /// Returns `true` when an undo step is available.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Returns `true` when a redo step is available.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns the number of retained undo snapshots.
    #[must_use]
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Returns the number of retained redo snapshots.
    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Returns a monotonically increasing revision counter.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns whether the project has unsaved changes.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the project as saved.
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// Replaces the project and clears history, for example after loading a file.
    pub fn replace_project(&mut self, project: Project) {
        self.project = project;
        self.undo.clear();
        self.redo.clear();
        self.revision = self.revision.saturating_add(1);
        self.dirty = false;
    }

    fn push_undo(&mut self, snapshot: HistorySnapshot) {
        if self.undo.len() == MAX_UNDO_DEPTH {
            self.undo.pop_front();
        }
        self.undo.push_back(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::EntityRef;
    use beacon_core::{AssetId, Frame, TimeRange, TrackId};
    use beacon_effects::{
        EffectInstance, EffectRegistry, EffectTypeId, KeyframeInterpolation, ParameterValue,
    };
    use beacon_media::{MediaAsset, MediaKind};
    use beacon_project::ProjectSettings;
    use beacon_timeline::{MarkerColor, TrackKind, TransitionKind};

    fn editor_with_asset() -> (Editor, AssetId, TrackId, TrackId) {
        let mut project = Project::new("Editor", ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "asset.mp4",
            "media/asset.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        let video_track = project.timeline().tracks()[0].id();
        let audio_track = project.timeline().tracks()[1].id();
        (Editor::new(project), asset_id, video_track, audio_track)
    }

    fn add_clip(asset_id: AssetId, track_id: TrackId) -> Command {
        Command::AddClip {
            track_id,
            asset_id,
            name: "clip".to_owned(),
            start: Frame::new(10),
            duration: Frame::new(100),
            source_start: Frame::ZERO,
        }
    }

    #[test]
    fn execute_records_undo_and_redo() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let result = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        assert_eq!(result.created.len(), 1);
        assert_eq!(editor.project().timeline().duration(), Frame::new(110));
        assert!(editor.can_undo());
        assert!(editor.is_dirty());

        assert!(editor.undo());
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
        assert!(editor.can_redo());

        assert!(editor.redo());
        assert_eq!(editor.project().timeline().duration(), Frame::new(110));
    }

    #[test]
    fn command_groups_apply_atomically_as_one_undo_step() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let commands = vec![
            add_clip(asset_id, video_track),
            Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "second".to_owned(),
                start: Frame::new(110),
                duration: Frame::new(40),
                source_start: Frame::ZERO,
            },
        ];
        let result = editor.execute_group(&commands).expect("group");
        assert_eq!(result.results.len(), 2);
        assert_eq!(result.created.len(), 2);
        assert_eq!(editor.undo_depth(), 1);
        assert_eq!(editor.project().timeline().duration(), Frame::new(150));
        let history = editor.history();
        assert_eq!(history.undo().len(), 1);
        assert_eq!(history.undo()[0].commands(), 2);
        assert_eq!(editor.undo_summary(), Some("Applied 2 commands"));

        assert!(editor.undo());
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
        assert_eq!(editor.redo_summary(), Some("Applied 2 commands"));
        assert!(editor.redo());
        assert_eq!(editor.project().timeline().duration(), Frame::new(150));
    }

    #[test]
    fn command_group_failure_rolls_back_everything() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let commands = vec![
            add_clip(asset_id, video_track),
            add_clip(asset_id, video_track),
        ];
        let error = editor.execute_group(&commands).expect_err("overlap");
        assert!(matches!(error, CommandError::GroupFailed { index: 1, .. }));
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
        assert!(!editor.can_undo());
        assert!(!editor.is_dirty());
    }

    #[test]
    fn undo_and_redo_depth_can_jump_multiple_steps() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        for (index, start) in [10_u64, 110, 210].into_iter().enumerate() {
            editor
                .execute(&Command::AddClip {
                    track_id: video_track,
                    asset_id,
                    name: format!("clip {index}"),
                    start: Frame::new(start),
                    duration: Frame::new(40),
                    source_start: Frame::ZERO,
                })
                .expect("clip");
        }
        assert_eq!(editor.undo_depth(), 3);
        assert_eq!(editor.undo_to_depth(1), 2);
        assert_eq!(editor.undo_depth(), 1);
        assert_eq!(editor.project().timeline().duration(), Frame::new(50));
        assert_eq!(editor.redo_to_depth(1), 1);
        assert_eq!(editor.project().timeline().duration(), Frame::new(150));
    }

    #[test]
    fn failed_commands_leave_project_unchanged() {
        let (mut editor, _, video_track, _) = editor_with_asset();
        let missing_asset = AssetId::new();
        let error = editor
            .execute(&add_clip(missing_asset, video_track))
            .expect_err("missing asset");
        assert!(matches!(error, CommandError::AssetNotFound(id) if id == missing_asset));
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
        assert!(!editor.can_undo());
        assert!(!editor.is_dirty());
    }

    #[test]
    fn transition_commands_apply_undo_and_redo() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let left = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "left".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(50),
                source_start: Frame::ZERO,
            })
            .expect("left clip");
        let left_id = match left.created.first() {
            Some(EntityRef::Clip(id)) => *id,
            other => panic!("unexpected left result: {other:?}"),
        };
        let right = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "right".to_owned(),
                start: Frame::new(50),
                duration: Frame::new(50),
                source_start: Frame::new(20),
            })
            .expect("right clip");
        let right_id = match right.created.first() {
            Some(EntityRef::Clip(id)) => *id,
            other => panic!("unexpected right result: {other:?}"),
        };
        let added = editor
            .execute(&Command::AddTransition {
                track_id: video_track,
                left_clip_id: left_id,
                right_clip_id: right_id,
                duration: Frame::new(10),
                kind: TransitionKind::CrossDissolve,
            })
            .expect("transition");
        let transition_id = match added.created.first() {
            Some(EntityRef::Transition(id)) => *id,
            other => panic!("unexpected transition result: {other:?}"),
        };
        assert_eq!(
            editor
                .project()
                .timeline()
                .track(video_track)
                .expect("track")
                .transitions()
                .len(),
            1
        );
        assert!(editor.undo());
        assert!(
            editor
                .project()
                .timeline()
                .track(video_track)
                .expect("track")
                .transitions()
                .is_empty()
        );
        assert!(editor.redo());
        assert_eq!(
            editor
                .project()
                .timeline()
                .transition(video_track, transition_id)
                .expect("transition")
                .duration(),
            Frame::new(10)
        );
    }

    #[test]
    fn new_command_clears_redo() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        assert!(editor.undo());
        assert!(editor.can_redo());
        editor
            .execute(&Command::RenameProject {
                name: "Renamed".to_owned(),
            })
            .expect("rename");
        assert!(!editor.can_redo());
    }

    #[test]
    fn save_and_replace_reset_dirty_state() {
        let (mut editor, _, _, _) = editor_with_asset();
        editor
            .execute(&Command::RenameProject {
                name: "Renamed".to_owned(),
            })
            .expect("rename");
        assert!(editor.is_dirty());
        editor.mark_saved();
        assert!(!editor.is_dirty());

        let project = Project::new("Loaded", ProjectSettings::default()).expect("project");
        editor.replace_project(project);
        assert!(!editor.is_dirty());
        assert!(!editor.can_undo());
        assert!(!editor.can_redo());
    }

    #[test]
    fn source_ranges_are_checked_against_asset_duration() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let command = Command::AddClip {
            track_id: video_track,
            asset_id,
            name: "too long".to_owned(),
            start: Frame::ZERO,
            duration: Frame::new(200),
            source_start: Frame::new(200),
        };
        assert!(matches!(
            editor.execute(&command),
            Err(CommandError::SourceRangeExceeded { .. })
        ));
    }

    #[test]
    fn assets_in_use_cannot_be_removed() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        assert!(matches!(
            editor.execute(&Command::RemoveMediaAsset { asset_id }),
            Err(CommandError::AssetInUse(id)) if id == asset_id
        ));
    }

    #[test]
    fn incompatible_media_and_track_kinds_are_rejected() {
        let (mut editor, asset_id, _, audio_track) = editor_with_asset();
        let error = editor
            .execute(&add_clip(asset_id, audio_track))
            .expect_err("video on audio track");
        assert!(matches!(
            error,
            CommandError::IncompatibleTrack {
                media: MediaKind::Video,
                track: TrackKind::Audio,
            }
        ));
        assert_eq!(editor.project().timeline().duration(), Frame::ZERO);
    }

    #[test]
    fn moving_a_clip_to_an_incompatible_track_is_rejected() {
        let (mut editor, asset_id, video_track, audio_track) = editor_with_asset();
        let result = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let error = editor
            .execute(&Command::MoveClipToTrack {
                from_track: video_track,
                clip_id,
                to_track: audio_track,
                new_start: Frame::ZERO,
            })
            .expect_err("move to audio track");
        assert!(matches!(
            error,
            CommandError::IncompatibleTrack {
                media: MediaKind::Video,
                track: TrackKind::Audio,
            }
        ));
        assert!(
            editor
                .project()
                .timeline()
                .clip(video_track, clip_id)
                .is_some()
        );
    }

    #[test]
    fn trim_beyond_source_is_rejected() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let result = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let error = editor
            .execute(&Command::TrimClip {
                track_id: video_track,
                clip_id,
                new_start: Frame::new(10),
                new_end: Frame::new(400),
            })
            .expect_err("trim beyond source");
        assert!(matches!(
            error,
            CommandError::SourceRangeExceeded { requested, available }
                if requested == Frame::new(390) && available == Frame::new(300)
        ));
        let clip = editor
            .project()
            .timeline()
            .clip(video_track, clip_id)
            .expect("clip");
        assert_eq!(clip.range().start(), Frame::new(10));
        assert_eq!(clip.range().duration(), Frame::new(100));
    }

    #[test]
    fn trim_before_source_start_is_rejected() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let result = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let error = editor
            .execute(&Command::TrimClip {
                track_id: video_track,
                clip_id,
                new_start: Frame::ZERO,
                new_end: Frame::new(50),
            })
            .expect_err("trim before source");
        assert!(matches!(
            error,
            CommandError::SourceRangeUnderflow { shortfall } if shortfall == Frame::new(10)
        ));
        let clip = editor
            .project()
            .timeline()
            .clip(video_track, clip_id)
            .expect("clip");
        assert_eq!(clip.range().start(), Frame::new(10));
        assert_eq!(clip.source_start(), Frame::ZERO);
    }

    #[test]
    fn insert_clip_preserves_effects_and_source_range() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let result = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "Source".to_owned(),
                start: Frame::new(10),
                duration: Frame::new(100),
                source_start: Frame::new(50),
            })
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let definition = EffectRegistry::with_builtins()
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity")
            .clone();
        let effect = EffectInstance::from_definition(&definition);
        let effect_id = effect.id();
        editor
            .execute(&Command::AddEffect {
                track_id: video_track,
                clip_id,
                effect,
            })
            .expect("add effect");
        editor
            .execute(&Command::SetEffectKeyframe {
                track_id: video_track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
                frame: Frame::new(60),
                value: ParameterValue::Float(0.25),
                interpolation: KeyframeInterpolation::Ease,
            })
            .expect("keyframe");
        let template = editor
            .project()
            .timeline()
            .clip(video_track, clip_id)
            .expect("clip")
            .clone();

        let result = editor
            .execute(&Command::InsertClip {
                track_id: video_track,
                clip: template,
                new_start: Frame::new(200),
            })
            .expect("insert clip");
        let EntityRef::Clip(pasted_id) = result.created[0] else {
            panic!("expected clip");
        };
        assert_ne!(pasted_id, clip_id);
        let pasted = editor
            .project()
            .timeline()
            .clip(video_track, pasted_id)
            .expect("pasted clip");
        assert_eq!(pasted.range().start(), Frame::new(200));
        assert_eq!(pasted.source_start(), Frame::new(50));
        assert_eq!(pasted.effects().len(), 1);
        assert_eq!(
            pasted.effects()[0]
                .keyframe_at("amount", Frame::new(60))
                .expect("keyframe")
                .value(),
            &ParameterValue::Float(0.25)
        );
    }

    #[test]
    fn split_command_creates_second_clip() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let result = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let split = editor
            .execute(&Command::SplitClip {
                track_id: video_track,
                clip_id,
                at: Frame::new(60),
            })
            .expect("split");
        assert_eq!(split.created.len(), 2);
        assert_eq!(editor.project().timeline().tracks()[0].clips().len(), 2);
    }

    #[test]
    fn ripple_duplicate_and_slip_commands_update_the_timeline() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let first = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add first");
        let EntityRef::Clip(first_id) = first.created[0] else {
            panic!("expected first clip");
        };
        let second = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "second".to_owned(),
                start: Frame::new(200),
                duration: Frame::new(100),
                source_start: Frame::ZERO,
            })
            .expect("add second");
        let EntityRef::Clip(second_id) = second.created[0] else {
            panic!("expected second clip");
        };

        editor
            .execute(&Command::RippleDeleteClip {
                track_id: video_track,
                clip_id: first_id,
            })
            .expect("ripple delete");
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, second_id)
                .expect("second")
                .range()
                .start(),
            Frame::new(100)
        );

        let duplicate = editor
            .execute(&Command::DuplicateClip {
                track_id: video_track,
                clip_id: second_id,
                new_start: Frame::new(200),
            })
            .expect("duplicate");
        let EntityRef::Clip(duplicate_id) = duplicate.created[0] else {
            panic!("expected duplicate");
        };
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, duplicate_id)
                .expect("duplicate")
                .range(),
            TimeRange::new(Frame::new(200), Frame::new(100))
        );

        editor
            .execute(&Command::SlipClip {
                track_id: video_track,
                clip_id: duplicate_id,
                delta: 50,
            })
            .expect("slip forward");
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, duplicate_id)
                .expect("duplicate")
                .source_start(),
            Frame::new(50)
        );
        assert!(matches!(
            editor.execute(&Command::SlipClip {
                track_id: video_track,
                clip_id: duplicate_id,
                delta: -100,
            }),
            Err(CommandError::SourceRangeUnderflow { shortfall }) if shortfall == Frame::new(50)
        ));
        assert!(matches!(
            editor.execute(&Command::SlipClip {
                track_id: video_track,
                clip_id: duplicate_id,
                delta: 300,
            }),
            Err(CommandError::SourceRangeExceeded { requested, available })
                if requested == Frame::new(450) && available == Frame::new(300)
        ));
    }

    #[test]
    fn roll_and_ripple_trim_commands_update_timeline_and_history() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let first = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "first".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(50),
                source_start: Frame::ZERO,
            })
            .expect("add first");
        let EntityRef::Clip(first_id) = first.created[0] else {
            panic!("expected first clip");
        };
        let second = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "second".to_owned(),
                start: Frame::new(50),
                duration: Frame::new(50),
                source_start: Frame::new(50),
            })
            .expect("add second");
        let EntityRef::Clip(second_id) = second.created[0] else {
            panic!("expected second clip");
        };

        editor
            .execute(&Command::RollEdit {
                track_id: video_track,
                left_clip_id: first_id,
                right_clip_id: second_id,
                at: Frame::new(60),
            })
            .expect("roll edit");
        let first_clip = editor
            .project()
            .timeline()
            .clip(video_track, first_id)
            .expect("first");
        assert_eq!(
            first_clip.range(),
            TimeRange::new(Frame::ZERO, Frame::new(60))
        );
        let second_clip = editor
            .project()
            .timeline()
            .clip(video_track, second_id)
            .expect("second");
        assert_eq!(
            second_clip.range(),
            TimeRange::new(Frame::new(60), Frame::new(40))
        );
        assert_eq!(second_clip.source_start(), Frame::new(60));

        editor
            .execute(&Command::RippleTrimClip {
                track_id: video_track,
                clip_id: first_id,
                new_start: Frame::ZERO,
                new_end: Frame::new(40),
            })
            .expect("ripple trim");
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, first_id)
                .expect("first")
                .range(),
            TimeRange::new(Frame::ZERO, Frame::new(40))
        );
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, second_id)
                .expect("second")
                .range(),
            TimeRange::new(Frame::new(40), Frame::new(40))
        );
        assert!(editor.undo());
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, second_id)
                .expect("second")
                .range()
                .start(),
            Frame::new(60)
        );
        assert!(editor.undo());
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, first_id)
                .expect("first")
                .range(),
            TimeRange::new(Frame::ZERO, Frame::new(50))
        );
    }

    #[test]
    fn slide_command_moves_neighbours_and_undoes() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let mut clip_ids = Vec::new();
        for (name, start, source_start) in [("first", 0, 0), ("middle", 50, 50), ("last", 100, 100)]
        {
            let result = editor
                .execute(&Command::AddClip {
                    track_id: video_track,
                    asset_id,
                    name: name.to_owned(),
                    start: Frame::new(start),
                    duration: Frame::new(50),
                    source_start: Frame::new(source_start),
                })
                .expect("add clip");
            let EntityRef::Clip(clip_id) = result.created[0] else {
                panic!("expected clip");
            };
            clip_ids.push(clip_id);
        }

        editor
            .execute(&Command::SlideClip {
                track_id: video_track,
                clip_id: clip_ids[1],
                delta: 10,
            })
            .expect("slide");
        let timeline = editor.project().timeline();
        assert_eq!(
            timeline
                .clip(video_track, clip_ids[0])
                .expect("first")
                .range(),
            TimeRange::new(Frame::ZERO, Frame::new(60))
        );
        assert_eq!(
            timeline
                .clip(video_track, clip_ids[1])
                .expect("middle")
                .range(),
            TimeRange::new(Frame::new(60), Frame::new(50))
        );
        let last = timeline.clip(video_track, clip_ids[2]).expect("last");
        assert_eq!(
            last.range(),
            TimeRange::new(Frame::new(110), Frame::new(40))
        );
        assert_eq!(last.source_start(), Frame::new(110));
        assert!(editor.undo());
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, clip_ids[1])
                .expect("middle")
                .range(),
            TimeRange::new(Frame::new(50), Frame::new(50))
        );
    }

    #[test]
    fn roll_and_ripple_trim_check_source_bounds() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let first = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "first".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(50),
                source_start: Frame::new(250),
            })
            .expect("add first");
        let EntityRef::Clip(first_id) = first.created[0] else {
            panic!("expected first clip");
        };
        let second = editor
            .execute(&Command::AddClip {
                track_id: video_track,
                asset_id,
                name: "second".to_owned(),
                start: Frame::new(50),
                duration: Frame::new(50),
                source_start: Frame::ZERO,
            })
            .expect("add second");
        let EntityRef::Clip(second_id) = second.created[0] else {
            panic!("expected second clip");
        };

        assert!(matches!(
            editor.execute(&Command::RollEdit {
                track_id: video_track,
                left_clip_id: first_id,
                right_clip_id: second_id,
                at: Frame::new(60),
            }),
            Err(CommandError::SourceRangeExceeded { requested, available })
                if requested == Frame::new(310) && available == Frame::new(300)
        ));
        assert!(matches!(
            editor.execute(&Command::RippleTrimClip {
                track_id: video_track,
                clip_id: first_id,
                new_start: Frame::ZERO,
                new_end: Frame::new(60),
            }),
            Err(CommandError::SourceRangeExceeded { requested, available })
                if requested == Frame::new(310) && available == Frame::new(300)
        ));
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, first_id)
                .expect("first")
                .range(),
            TimeRange::new(Frame::ZERO, Frame::new(50))
        );
    }

    #[test]
    fn effect_keyframe_commands_update_and_undo() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        let result = editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        let EntityRef::Clip(clip_id) = result.created[0] else {
            panic!("expected clip");
        };
        let opacity = EffectRegistry::with_builtins()
            .get(&EffectTypeId::new("opacity").expect("id"))
            .expect("opacity")
            .clone();
        let effect = EffectInstance::from_definition(&opacity);
        let effect_id = effect.id();
        editor
            .execute(&Command::AddEffect {
                track_id: video_track,
                clip_id,
                effect,
            })
            .expect("add effect");

        editor
            .execute(&Command::SetEffectKeyframe {
                track_id: video_track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
                frame: Frame::ZERO,
                value: ParameterValue::Float(0.0),
                interpolation: KeyframeInterpolation::Linear,
            })
            .expect("first keyframe");
        editor
            .execute(&Command::SetEffectKeyframe {
                track_id: video_track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
                frame: Frame::new(50),
                value: ParameterValue::Float(1.0),
                interpolation: KeyframeInterpolation::Linear,
            })
            .expect("second keyframe");

        let effect = editor
            .project()
            .timeline()
            .clip(video_track, clip_id)
            .expect("clip")
            .effect(effect_id)
            .expect("effect");
        assert_eq!(
            effect.value_at("amount", Frame::new(25)),
            Some(ParameterValue::Float(0.5))
        );
        assert_eq!(effect.keyframes_for("amount").len(), 2);

        assert!(matches!(
            editor.execute(&Command::SetEffectKeyframe {
                track_id: video_track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
                frame: Frame::new(100),
                value: ParameterValue::Float(1.0),
                interpolation: KeyframeInterpolation::Linear,
            }),
            Err(CommandError::Invalid(_))
        ));
        assert_eq!(
            editor
                .project()
                .timeline()
                .clip(video_track, clip_id)
                .expect("clip")
                .effect(effect_id)
                .expect("effect")
                .keyframes_for("amount")
                .len(),
            2
        );

        editor
            .execute(&Command::RemoveEffectKeyframe {
                track_id: video_track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
                frame: Frame::ZERO,
            })
            .expect("remove keyframe");
        assert!(
            editor
                .project()
                .timeline()
                .clip(video_track, clip_id)
                .expect("clip")
                .effect(effect_id)
                .expect("effect")
                .keyframe_at("amount", Frame::ZERO)
                .is_none()
        );
        assert!(editor.undo());
        assert!(
            editor
                .project()
                .timeline()
                .clip(video_track, clip_id)
                .expect("clip")
                .effect(effect_id)
                .expect("effect")
                .keyframe_at("amount", Frame::ZERO)
                .is_some()
        );

        editor
            .execute(&Command::ClearEffectKeyframes {
                track_id: video_track,
                clip_id,
                effect_id,
                parameter: "amount".to_owned(),
            })
            .expect("clear keyframes");
        assert!(
            editor
                .project()
                .timeline()
                .clip(video_track, clip_id)
                .expect("clip")
                .effect(effect_id)
                .expect("effect")
                .keyframes_for("amount")
                .is_empty()
        );
    }

    #[test]
    fn marker_commands_update_timeline_and_history() {
        let (mut editor, _, _, _) = editor_with_asset();
        let result = editor
            .execute(&Command::AddMarker {
                frame: Frame::new(45),
                name: "Intro".to_owned(),
                color: MarkerColor::Blue,
            })
            .expect("add marker");
        let EntityRef::Marker(marker_id) = result.created[0] else {
            panic!("expected marker");
        };
        assert_eq!(
            editor
                .project()
                .timeline()
                .marker(marker_id)
                .expect("marker")
                .name(),
            "Intro"
        );

        editor
            .execute(&Command::RenameMarker {
                marker_id,
                name: "Opening".to_owned(),
            })
            .expect("rename marker");
        editor
            .execute(&Command::SetMarkerColor {
                marker_id,
                color: MarkerColor::Green,
            })
            .expect("recolor marker");
        editor
            .execute(&Command::MoveMarker {
                marker_id,
                frame: Frame::new(60),
            })
            .expect("move marker");
        let marker = editor
            .project()
            .timeline()
            .marker(marker_id)
            .expect("marker");
        assert_eq!(marker.name(), "Opening");
        assert_eq!(marker.color(), MarkerColor::Green);
        assert_eq!(marker.frame(), Frame::new(60));

        editor
            .execute(&Command::RemoveMarker { marker_id })
            .expect("remove marker");
        assert!(editor.project().timeline().marker(marker_id).is_none());
        assert!(editor.undo());
        assert!(editor.project().timeline().marker(marker_id).is_some());
    }

    #[test]
    fn in_out_and_range_commands_update_timeline_and_history() {
        let (mut editor, asset_id, video_track, _) = editor_with_asset();
        editor
            .execute(&add_clip(asset_id, video_track))
            .expect("add clip");
        editor
            .execute(&Command::SetInPoint {
                frame: Frame::new(10),
            })
            .expect("in point");
        editor
            .execute(&Command::SetOutPoint {
                frame: Frame::new(60),
            })
            .expect("out point");
        assert_eq!(
            editor.project().timeline().work_range(),
            Some(TimeRange::new(Frame::new(10), Frame::new(50)))
        );

        editor
            .execute(&Command::RippleDeleteRange {
                start: Frame::new(10),
                end: Frame::new(60),
            })
            .expect("delete range");
        let clip = editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .next()
            .expect("clip");
        assert_eq!(clip.range(), TimeRange::new(Frame::new(10), Frame::new(50)));
        assert_eq!(clip.source_start(), Frame::new(50));

        assert!(editor.undo());
        let clip = editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .next()
            .expect("clip");
        assert_eq!(
            clip.range(),
            TimeRange::new(Frame::new(10), Frame::new(100))
        );
        assert_eq!(clip.source_start(), Frame::ZERO);

        editor.execute(&Command::ClearInOut).expect("clear range");
        assert!(editor.project().timeline().work_range().is_none());
    }
}
