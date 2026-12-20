//! Main application shell and panels.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use beacon_audio::MediaAudioSource;
use beacon_command::{Command, CommandBatchResult, CommandResult, Editor, EntityRef};
use beacon_core::{
    AssetId, ClipId, Frame, FrameRate, MarkerId, Resolution, SampleRate, TimeRange, TrackId,
    TransitionId,
};
use beacon_effects::{
    EffectInstance, EffectRegistry, KeyframeInterpolation, ParameterKind, ParameterValue,
};
use beacon_export::{
    ExportJobId, ExportPreset, ExportQueue, ExportReport, ExportRunError, export_project,
};
use beacon_media::{
    FfmpegSidecar, MediaAsset, MediaBackend, MediaEvent, MediaJob, MediaKind, MediaWorker,
    WaveformPeaks,
};
use beacon_playback::{
    AudioLevels, AudioOutput, PlaybackClock, RenderJob, RenderWorker, RenderedFrame,
};
use beacon_project::{Project, ProjectSettings};
use beacon_render::{MediaFrameSource, PreviewQuality, RenderRequest, RgbaHistogram, plan_frame};
use beacon_timeline::{Clip, MarkerColor, TrackKind, TransitionKind};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, vec2,
};

use crate::demo;
use crate::theme::{self, ACCENT, GRID, TEXT, TEXT_DIM};
use crate::timeline_view::{self, ClipDrag, TimelineAction, TimelineSelection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    track_id: TrackId,
    clip_id: ClipId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TransitionSelection {
    track_id: TrackId,
    transition_id: TransitionId,
}

struct TransitionData {
    track_id: TrackId,
    transition_id: TransitionId,
    kind: TransitionKind,
    duration: Frame,
    max_duration: Frame,
    left_name: String,
    right_name: String,
}

struct TransitionCandidate {
    kind: TransitionKind,
    right_clip_id: ClipId,
    duration: Frame,
    max_duration: Frame,
}

struct ClipData {
    track_id: TrackId,
    clip_id: ClipId,
    track_name: String,
    track_kind: TrackKind,
    name: String,
    range: TimeRange,
    source_start: Frame,
    enabled: bool,
    effects: Vec<EffectInstance>,
}

struct PendingImport {
    name: String,
    path: PathBuf,
}

#[derive(Clone, Debug)]
struct Clipboard {
    clips: Vec<ClipboardClip>,
}

#[derive(Clone, Debug)]
struct ClipboardClip {
    clip: Clip,
    source_track_id: TrackId,
    track_kind: TrackKind,
    offset: Frame,
}

enum ExportEvent {
    Progress {
        job_id: ExportJobId,
        progress: f32,
    },
    Finished {
        job_id: ExportJobId,
        result: Result<ExportReport, ExportRunError>,
    },
}

/// The Beacon desktop application.
pub(crate) struct BeaconApp {
    editor: Editor,
    registry: EffectRegistry,
    project_path: Option<PathBuf>,
    worker: Option<MediaWorker>,
    backend: Option<Arc<dyn MediaBackend>>,
    renderer: Option<RenderWorker>,
    rendered_frame: Option<(RenderRequest, egui::TextureHandle)>,
    pending_render: Option<(u64, RenderRequest)>,
    failed_render: Option<(u64, RenderRequest)>,
    render_generation: u64,
    clock: PlaybackClock,
    audio_output: Option<AudioOutput>,
    audio_levels: AudioLevels,
    histogram: Option<RgbaHistogram>,
    export_queue: ExportQueue,
    export_projects: HashMap<ExportJobId, Project>,
    export_queue_open: bool,
    export_rx: Option<Receiver<ExportEvent>>,
    export_cancel: Option<Arc<AtomicBool>>,
    pending_imports: HashMap<AssetId, PendingImport>,
    thumbnails: HashMap<AssetId, egui::TextureHandle>,
    waveforms: HashMap<AssetId, WaveformPeaks>,
    playhead: Frame,
    playing: bool,
    looping: bool,
    selected: Option<Selection>,
    selected_clips: Vec<Selection>,
    selected_transition: Option<TransitionSelection>,
    clip_name_edit: Option<(ClipId, String)>,
    marker_name_edit: Option<(MarkerId, String)>,
    clipboard: Option<Clipboard>,
    drag: Option<ClipDrag>,
    history_open: bool,
    snap_enabled: bool,
    status: String,
    error: Option<String>,
    new_track_name: String,
    new_track_kind: TrackKind,
    zoom_px_per_second: f32,
}

impl BeaconApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let (worker, backend, backend_error) = match FfmpegSidecar::discover() {
            Ok(backend) => {
                let backend: Arc<dyn MediaBackend> = Arc::new(backend);
                (
                    Some(MediaWorker::new(Arc::clone(&backend), 2, 32)),
                    Some(backend),
                    None,
                )
            },
            Err(error) => (
                None,
                None,
                Some(format!(
                    "Media backend unavailable: {error}. Install FFmpeg and restart Beacon."
                )),
            ),
        };
        Self::from_editor(
            Editor::new(demo::demo_project()),
            worker,
            backend,
            backend_error,
        )
    }

    fn from_editor(
        editor: Editor,
        worker: Option<MediaWorker>,
        backend: Option<Arc<dyn MediaBackend>>,
        startup_error: Option<String>,
    ) -> Self {
        let renderer = backend
            .as_ref()
            .map(|backend| RenderWorker::new(Arc::clone(backend)));
        let frame_rate = editor.project().settings().frame_rate();
        Self {
            editor,
            registry: EffectRegistry::with_builtins(),
            project_path: None,
            worker,
            backend,
            renderer,
            rendered_frame: None,
            pending_render: None,
            failed_render: None,
            render_generation: 0,
            clock: PlaybackClock::new(frame_rate),
            audio_output: None,
            audio_levels: AudioLevels::default(),
            histogram: None,
            export_queue: ExportQueue::new(),
            export_projects: HashMap::new(),
            export_queue_open: false,
            export_rx: None,
            export_cancel: None,
            pending_imports: HashMap::new(),
            thumbnails: HashMap::new(),
            waveforms: HashMap::new(),
            playhead: Frame::ZERO,
            playing: false,
            looping: false,
            selected: None,
            selected_clips: Vec::new(),
            selected_transition: None,
            clip_name_edit: None,
            marker_name_edit: None,
            clipboard: None,
            drag: None,
            history_open: false,
            snap_enabled: true,
            status: "Ready. Select a clip or press Play.".to_owned(),
            error: startup_error,
            new_track_name: "Track".to_owned(),
            new_track_kind: TrackKind::Video,
            zoom_px_per_second: 80.0,
        }
    }

    fn apply(&mut self, command: Command) -> Option<CommandResult> {
        self.stop_playback();
        self.invalidate_preview();
        let result = match self.editor.execute(&command) {
            Ok(result) => {
                self.status = result.summary.clone();
                self.error = None;
                Some(result)
            },
            Err(error) => {
                self.error = Some(error.to_string());
                None
            },
        };
        self.drag = None;
        self.validate_selection();
        result
    }

    fn apply_group(&mut self, commands: Vec<Command>) -> Option<CommandBatchResult> {
        if commands.is_empty() {
            return None;
        }
        self.stop_playback();
        self.invalidate_preview();
        let result = match self.editor.execute_group(&commands) {
            Ok(result) => {
                self.status = result.summary.clone();
                self.error = None;
                Some(result)
            },
            Err(error) => {
                self.error = Some(error.to_string());
                None
            },
        };
        self.drag = None;
        self.validate_selection();
        result
    }

    fn select_only(&mut self, selection: Selection) {
        self.selected = Some(selection);
        self.selected_clips.clear();
        self.selected_clips.push(selection);
        self.selected_transition = None;
    }

    fn toggle_selection(&mut self, selection: Selection) {
        if let Some(index) = self
            .selected_clips
            .iter()
            .position(|selected| *selected == selection)
        {
            self.selected_clips.remove(index);
            if self.selected == Some(selection) {
                self.selected = self.selected_clips.last().copied();
            }
        } else {
            self.selected_clips.push(selection);
            self.selected = Some(selection);
        }
        self.selected_transition = None;
    }

    fn set_selection(&mut self, selections: Vec<Selection>) {
        let mut unique = Vec::with_capacity(selections.len());
        for selection in selections {
            if !unique.contains(&selection) {
                unique.push(selection);
            }
        }
        self.selected = unique.last().copied();
        self.selected_clips = unique;
        self.selected_transition = None;
    }

    fn clear_selection(&mut self) {
        self.selected = None;
        self.selected_clips.clear();
    }

    fn selection_list(&self) -> &[Selection] {
        &self.selected_clips
    }

    fn selection_count(&self) -> usize {
        self.selected_clips.len()
    }

    fn is_clip_selected(&self, track_id: TrackId, clip_id: ClipId) -> bool {
        self.selection_list()
            .iter()
            .any(|selection| selection.track_id == track_id && selection.clip_id == clip_id)
    }

    fn single_selection(&self) -> Option<Selection> {
        let selections = self.selection_list();
        (selections.len() == 1).then(|| selections[0])
    }

    fn select_all_clips(&mut self) {
        let selections = self
            .editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| {
                track.clips().iter().map(move |clip| Selection {
                    track_id: track.id(),
                    clip_id: clip.id(),
                })
            })
            .collect::<Vec<_>>();
        if selections.is_empty() {
            self.status = "No clips to select.".to_owned();
            return;
        }
        let count = selections.len();
        self.set_selection(selections);
        self.status = format!("Selected {count} clips.");
    }

    fn timeline_selection(&self) -> TimelineSelection {
        TimelineSelection {
            clips: self
                .selection_list()
                .iter()
                .map(|selection| (selection.track_id, selection.clip_id))
                .collect(),
            transition: self
                .selected_transition
                .map(|selection| (selection.track_id, selection.transition_id)),
        }
    }

    fn move_selection_by(&mut self, origin: Frame, new_start: Frame) {
        let delta = i128::from(new_start.get()) - i128::from(origin.get());
        if delta == 0 {
            return;
        }
        let mut moves = Vec::new();
        for &selection in self.selection_list() {
            let Some((track, clip)) = self
                .editor
                .project()
                .timeline()
                .find_clip(selection.clip_id)
            else {
                self.error = Some("A selected clip no longer exists.".to_owned());
                return;
            };
            if track.id() != selection.track_id {
                self.error = Some("A selected clip no longer belongs to this track.".to_owned());
                return;
            }
            let candidate = i128::from(clip.range().start().get()) + delta;
            let Ok(candidate) = u64::try_from(candidate) else {
                self.error = Some("The selection cannot move before frame zero.".to_owned());
                return;
            };
            let new_start = Frame::new(candidate);
            if new_start != clip.range().start() {
                moves.push((
                    new_start,
                    Command::MoveClip {
                        track_id: selection.track_id,
                        clip_id: selection.clip_id,
                        new_start,
                    },
                ));
            }
        }
        if moves.is_empty() {
            return;
        }
        // Moving right-to-left (or left-to-right for a negative delta) keeps
        // adjacent selected clips from colliding with each other mid-group.
        if delta > 0 {
            moves.sort_by_key(|left| std::cmp::Reverse(left.0));
        } else {
            moves.sort_by_key(|left| left.0);
        }
        let commands: Vec<Command> = moves.into_iter().map(|(_, command)| command).collect();
        let count = commands.len();
        if self.apply_group(commands).is_some() {
            self.status = format!("Moved {count} clips.");
        }
    }

    fn undo_to_depth(&mut self, depth: usize) {
        self.stop_playback();
        let steps = self.editor.undo_to_depth(depth);
        if steps > 0 {
            self.invalidate_preview();
            self.drag = None;
            self.validate_selection();
            self.status = format!("Undid {steps} steps.");
        }
    }

    fn redo_to_depth(&mut self, depth: usize) {
        self.stop_playback();
        let steps = self.editor.redo_to_depth(depth);
        if steps > 0 {
            self.invalidate_preview();
            self.drag = None;
            self.validate_selection();
            self.status = format!("Redid {steps} steps.");
        }
    }

    fn undo(&mut self) {
        self.stop_playback();
        self.editor.undo();
        self.invalidate_preview();
        self.drag = None;
        self.validate_selection();
    }

    fn redo(&mut self) {
        self.stop_playback();
        self.editor.redo();
        self.invalidate_preview();
        self.drag = None;
        self.validate_selection();
    }

    fn invalidate_preview(&mut self) {
        self.render_generation = self.render_generation.wrapping_add(1);
        self.pending_render = None;
        self.failed_render = None;
        self.rendered_frame = None;
        self.histogram = None;
    }

    fn validate_selection(&mut self) {
        self.selected_clips.retain(|selection| {
            self.editor
                .project()
                .timeline()
                .find_clip(selection.clip_id)
                .is_some_and(|(track, _)| track.id() == selection.track_id)
        });
        if let Some(primary) = self.selected {
            let still_exists = self
                .editor
                .project()
                .timeline()
                .find_clip(primary.clip_id)
                .is_some_and(|(track, _)| track.id() == primary.track_id);
            if !still_exists {
                self.selected = None;
            }
        }
        if self.selected_clips.is_empty() {
            self.selected_clips.extend(self.selected);
        } else if let Some(primary) = self.selected
            && !self.selected_clips.contains(&primary)
        {
            self.selected_clips.push(primary);
        }
        if self.selected.is_none() {
            self.selected = self.selected_clips.last().copied();
        }
        if self.selected_clips.is_empty() {
            self.selected = None;
        }
        if let Some(selection) = self.selected_transition {
            let still_exists = self
                .editor
                .project()
                .timeline()
                .transition(selection.track_id, selection.transition_id)
                .is_some();
            if !still_exists {
                self.selected_transition = None;
            }
        }
        if self.drag.is_some_and(|drag| {
            self.editor
                .project()
                .timeline()
                .find_clip(drag.clip_id)
                .is_none_or(|(track, _)| track.id() != drag.track_id)
        }) {
            self.drag = None;
        }
    }

    fn duplicate_selected(&mut self) {
        let selections = self.selection_list();
        if selections.is_empty() {
            return;
        }
        let mut min_starts: HashMap<TrackId, Frame> = HashMap::new();
        let mut entries = Vec::new();
        for &selection in selections {
            let Some((track, clip)) = self
                .editor
                .project()
                .timeline()
                .find_clip(selection.clip_id)
            else {
                continue;
            };
            if track.id() != selection.track_id {
                continue;
            }
            let start = clip.range().start();
            min_starts
                .entry(track.id())
                .and_modify(|min| {
                    if start < *min {
                        *min = start;
                    }
                })
                .or_insert(start);
            entries.push((selection, start));
        }
        let mut commands = Vec::new();
        let mut destinations = Vec::new();
        for (selection, start) in entries {
            let Some(track) = self.editor.project().timeline().track(selection.track_id) else {
                continue;
            };
            let min_start = min_starts
                .get(&selection.track_id)
                .copied()
                .unwrap_or(Frame::ZERO);
            let new_start = track
                .duration()
                .saturating_add(start.saturating_sub(min_start));
            commands.push(Command::DuplicateClip {
                track_id: selection.track_id,
                clip_id: selection.clip_id,
                new_start,
            });
            destinations.push(selection.track_id);
        }
        let count = commands.len();
        if let Some(result) = self.apply_group(commands) {
            let selections = result
                .created
                .iter()
                .filter_map(|entity| match entity {
                    EntityRef::Clip(clip_id) => Some(*clip_id),
                    _ => None,
                })
                .zip(destinations)
                .map(|(clip_id, track_id)| Selection { track_id, clip_id })
                .collect();
            self.set_selection(selections);
            self.status = format!("Duplicated {count} clips.");
        }
    }

    fn copy_selected(&mut self) -> bool {
        let selections = self.selection_list();
        if selections.is_empty() {
            self.error = Some("Select a clip to copy.".to_owned());
            return false;
        }
        let mut clips = Vec::new();
        for &selection in selections {
            let Some((track, clip)) = self
                .editor
                .project()
                .timeline()
                .find_clip(selection.clip_id)
            else {
                self.error = Some("A selected clip no longer exists.".to_owned());
                return false;
            };
            if track.id() != selection.track_id {
                self.error = Some("A selected clip no longer belongs to this track.".to_owned());
                return false;
            }
            clips.push((selection, clip.clone(), track.kind()));
        }
        let Some(min_start) = clips.iter().map(|(_, clip, _)| clip.range().start()).min() else {
            self.error = Some("Select a clip to copy.".to_owned());
            return false;
        };
        let count = clips.len();
        let clipboard = Clipboard {
            clips: clips
                .into_iter()
                .map(|(selection, clip, track_kind)| ClipboardClip {
                    offset: clip.range().start().saturating_sub(min_start),
                    clip,
                    source_track_id: selection.track_id,
                    track_kind,
                })
                .collect(),
        };
        self.clipboard = Some(clipboard);
        self.status = format!("Copied {count} clips.");
        self.error = None;
        true
    }

    fn select_adjacent_clip(&mut self, forward: bool) {
        if self.playing {
            self.stop_playback();
        }
        let mut clips = self
            .editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| {
                track
                    .clips()
                    .iter()
                    .map(move |clip| (track.id(), clip.id(), clip.range().start()))
            })
            .collect::<Vec<_>>();
        if clips.is_empty() {
            self.status = "No clips to select.".to_owned();
            return;
        }
        clips.sort_by_key(|(_, _, start)| *start);
        let target = self
            .selected
            .and_then(|selection| {
                clips
                    .iter()
                    .position(|(track_id, clip_id, _)| {
                        *track_id == selection.track_id && *clip_id == selection.clip_id
                    })
                    .map(|index| {
                        if forward {
                            (index + 1).min(clips.len() - 1)
                        } else {
                            index.saturating_sub(1)
                        }
                    })
            })
            .unwrap_or(if forward { 0 } else { clips.len() - 1 });
        let (track_id, clip_id, start) = clips[target];
        self.select_only(Selection { track_id, clip_id });
        self.playhead = start;
        self.status = if forward {
            "Selected next clip.".to_owned()
        } else {
            "Selected previous clip.".to_owned()
        };
    }

    fn cut_selected(&mut self) {
        if !self.copy_selected() {
            return;
        }
        self.delete_selected();
    }

    fn delete_selected(&mut self) {
        let commands = self
            .selection_list()
            .iter()
            .map(|selection| Command::RemoveClip {
                track_id: selection.track_id,
                clip_id: selection.clip_id,
            })
            .collect::<Vec<_>>();
        if commands.is_empty() {
            return;
        }
        let count = commands.len();
        if self.apply_group(commands).is_some() {
            self.status = format!("Deleted {count} clips.");
        }
    }

    fn split_selected(&mut self) {
        let mut commands = Vec::new();
        for &selection in self.selection_list() {
            let Some((_, clip)) = self
                .editor
                .project()
                .timeline()
                .find_clip(selection.clip_id)
            else {
                continue;
            };
            if self.playhead > clip.range().start() && self.playhead < clip.range().end() {
                commands.push(Command::SplitClip {
                    track_id: selection.track_id,
                    clip_id: selection.clip_id,
                    at: self.playhead,
                });
            }
        }
        if commands.is_empty() {
            self.status = "Place the playhead inside a selected clip to split.".to_owned();
            return;
        }
        let count = commands.len();
        if self.apply_group(commands).is_some() {
            self.status = format!("Split {count} clips.");
        }
    }

    fn move_selected_to_playhead(&mut self) {
        let Some(selection) = self.selected else {
            return;
        };
        let Some((_, clip)) = self
            .editor
            .project()
            .timeline()
            .find_clip(selection.clip_id)
        else {
            return;
        };
        let origin = clip.range().start();
        self.move_selection_by(origin, self.playhead);
    }

    fn paste_clip(&mut self) {
        let Some(clipboard) = self.clipboard.clone() else {
            self.error = Some("Clipboard is empty. Copy a clip first.".to_owned());
            return;
        };
        if clipboard.clips.is_empty() {
            self.error = Some("Clipboard is empty. Copy a clip first.".to_owned());
            return;
        }
        let mut commands = Vec::new();
        let mut destinations = Vec::new();
        for entry in &clipboard.clips {
            let accepts = |track_kind: TrackKind| track_kind == entry.track_kind;
            let track_id = self
                .editor
                .project()
                .timeline()
                .track(entry.source_track_id)
                .filter(|track| accepts(track.kind()))
                .map(|track| track.id())
                .or_else(|| {
                    self.editor
                        .project()
                        .timeline()
                        .tracks()
                        .iter()
                        .find(|track| accepts(track.kind()))
                        .map(|track| track.id())
                });
            let Some(track_id) = track_id else {
                self.error = Some(format!(
                    "No compatible {:?} track is available for this clip.",
                    entry.track_kind
                ));
                return;
            };
            commands.push(Command::InsertClip {
                track_id,
                clip: entry.clip.clone(),
                new_start: self.playhead.saturating_add(entry.offset),
            });
            destinations.push(track_id);
        }
        let count = commands.len();
        if let Some(result) = self.apply_group(commands) {
            let selections = result
                .created
                .iter()
                .filter_map(|entity| match entity {
                    EntityRef::Clip(clip_id) => Some(*clip_id),
                    _ => None,
                })
                .zip(destinations)
                .map(|(clip_id, track_id)| Selection { track_id, clip_id })
                .collect();
            self.set_selection(selections);
            self.status = format!("Pasted {count} clips.");
        }
    }

    fn ripple_delete_selected(&mut self) {
        let Some(selection) = self.selected else {
            return;
        };
        self.apply(Command::RippleDeleteClip {
            track_id: selection.track_id,
            clip_id: selection.clip_id,
        });
    }

    fn slip_selected(&mut self, delta: i64) {
        let Some(selection) = self.selected else {
            return;
        };
        self.apply(Command::SlipClip {
            track_id: selection.track_id,
            clip_id: selection.clip_id,
            delta,
        });
    }

    fn can_slide_selected(&self) -> bool {
        let Some(selection) = self.selected else {
            return false;
        };
        let Some(track) = self.editor.project().timeline().track(selection.track_id) else {
            return false;
        };
        let Some(index) = track
            .clips()
            .iter()
            .position(|clip| clip.id() == selection.clip_id)
        else {
            return false;
        };
        let Some(clip) = track.clips().get(index) else {
            return false;
        };
        let Some(previous) = index
            .checked_sub(1)
            .and_then(|index| track.clips().get(index))
        else {
            return false;
        };
        let Some(next) = track.clips().get(index + 1) else {
            return false;
        };
        previous.range().end() == clip.range().start() && next.range().start() == clip.range().end()
    }

    fn slide_selected(&mut self, delta: i64) {
        let Some(selection) = self.selected else {
            return;
        };
        self.apply(Command::SlideClip {
            track_id: selection.track_id,
            clip_id: selection.clip_id,
            delta,
        });
    }

    fn roll_with_next_target(&self) -> Option<(Selection, Selection)> {
        let selection = self.selected?;
        let track = self.editor.project().timeline().track(selection.track_id)?;
        let index = track
            .clips()
            .iter()
            .position(|clip| clip.id() == selection.clip_id)?;
        let left = track.clips().get(index)?;
        let right = track.clips().get(index + 1)?;
        if left.range().end() != right.range().start()
            || self.playhead <= left.range().start()
            || self.playhead >= right.range().end()
        {
            return None;
        }
        Some((
            selection,
            Selection {
                track_id: selection.track_id,
                clip_id: right.id(),
            },
        ))
    }

    fn roll_with_next(&mut self) {
        let Some((left, right)) = self.roll_with_next_target() else {
            self.status =
                "Select a clip with an adjacent next clip and place the playhead inside the pair."
                    .to_owned();
            return;
        };
        self.apply(Command::RollEdit {
            track_id: left.track_id,
            left_clip_id: left.clip_id,
            right_clip_id: right.clip_id,
            at: self.playhead,
        });
    }

    fn can_ripple_trim_selected(&self) -> bool {
        let Some(data) = self.selected_clip_data() else {
            return false;
        };
        self.playhead > data.range.start() && self.playhead != data.range.end()
    }

    fn ripple_trim_selected(&mut self) {
        let Some(data) = self.selected_clip_data() else {
            return;
        };
        if self.playhead <= data.range.start() || self.playhead == data.range.end() {
            self.status = "Place the playhead inside or after the selected clip.".to_owned();
            return;
        }
        self.apply(Command::RippleTrimClip {
            track_id: data.track_id,
            clip_id: data.clip_id,
            new_start: data.range.start(),
            new_end: self.playhead,
        });
    }

    fn add_marker_at_playhead(&mut self) {
        let number = self.editor.project().timeline().markers().len() + 1;
        self.apply(Command::AddMarker {
            frame: self.playhead,
            name: format!("Marker {number}"),
            color: MarkerColor::Blue,
        });
    }

    fn remove_marker(&mut self, marker_id: MarkerId) {
        self.apply(Command::RemoveMarker { marker_id });
    }

    fn set_in_point(&mut self) {
        self.apply(Command::SetInPoint {
            frame: self.playhead,
        });
    }

    fn set_out_point(&mut self) {
        self.apply(Command::SetOutPoint {
            frame: self.playhead,
        });
    }

    fn clear_in_out(&mut self) {
        self.apply(Command::ClearInOut);
    }

    fn ripple_delete_range(&mut self) {
        let Some(range) = self.editor.project().timeline().work_range() else {
            self.status = "Set both in and out points before deleting a range.".to_owned();
            return;
        };
        self.apply(Command::RippleDeleteRange {
            start: range.start(),
            end: range.end(),
        });
    }

    fn jump_to_previous_marker(&mut self) {
        if self.playing {
            self.stop_playback();
        }
        if let Some(marker) = self
            .editor
            .project()
            .timeline()
            .markers()
            .iter()
            .rev()
            .find(|marker| marker.frame() < self.playhead)
        {
            self.playhead = marker.frame();
        }
    }

    fn jump_to_next_marker(&mut self) {
        if self.playing {
            self.stop_playback();
        }
        if let Some(marker) = self
            .editor
            .project()
            .timeline()
            .markers()
            .iter()
            .find(|marker| marker.frame() > self.playhead)
        {
            self.playhead = marker.frame();
        }
    }

    fn timecode(&self, frame: Frame) -> String {
        self.editor
            .project()
            .settings()
            .frame_rate()
            .timecode(frame)
            .to_string()
    }

    fn reset_view(&mut self) {
        self.stop_playback();
        self.playhead = Frame::ZERO;
        self.clear_selection();
        self.selected_transition = None;
        self.drag = None;
    }

    fn media_paths(&self) -> HashMap<AssetId, PathBuf> {
        media_paths_for(self.editor.project())
    }

    fn has_audio_tracks(&self) -> bool {
        self.editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .any(|track| track.kind() == TrackKind::Audio && !track.clips().is_empty())
    }

    fn stop_playback(&mut self) {
        self.clock.stop(Instant::now());
        self.playing = false;
        self.audio_levels = AudioLevels::default();
        if let Some(mut audio) = self.audio_output.take() {
            audio.stop();
        }
    }

    fn poll_render_events(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        let mut closed = false;
        if let Some(renderer) = &self.renderer {
            loop {
                match renderer.try_recv() {
                    Ok(Some(event)) => events.push(event),
                    Ok(None) => break,
                    Err(_) => {
                        closed = true;
                        break;
                    },
                }
            }
        }
        for event in events {
            self.handle_rendered_frame(ctx, event);
        }
        if closed {
            self.renderer = None;
            self.pending_render = None;
            if self.error.is_none() {
                self.error = Some("The preview renderer stopped unexpectedly.".to_owned());
            }
        } else if self.pending_render.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    fn handle_rendered_frame(&mut self, ctx: &egui::Context, rendered: RenderedFrame) {
        if rendered.generation != self.render_generation {
            return;
        }
        if self.pending_render.is_some_and(|(generation, request)| {
            generation == rendered.generation && request == rendered.request
        }) {
            self.pending_render = None;
        }
        match rendered.result {
            Ok(frame) => {
                let resolution = frame.resolution();
                self.histogram = Some(RgbaHistogram::from_rgba(frame.rgba()));
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [resolution.width() as usize, resolution.height() as usize],
                    frame.rgba(),
                );
                let texture = ctx.load_texture(
                    "beacon-composite-preview",
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.rendered_frame = Some((rendered.request, texture));
                if self
                    .error
                    .as_deref()
                    .is_some_and(|error| error.starts_with("Preview render failed:"))
                {
                    self.error = None;
                }
            },
            Err(error) => {
                self.failed_render = Some((rendered.generation, rendered.request));
                self.error = Some(format!("Preview render failed: {error}"));
            },
        }
        ctx.request_repaint();
    }

    fn request_composited_frame(
        &mut self,
        ctx: &egui::Context,
        request: RenderRequest,
        plan: beacon_render::RenderPlan,
        paths: HashMap<AssetId, PathBuf>,
    ) {
        let generation = self.render_generation;
        if self
            .failed_render
            .is_some_and(|(failed_generation, failed_request)| {
                failed_generation != generation || failed_request != request
            })
        {
            self.failed_render = None;
        }
        if self
            .pending_render
            .is_some_and(|(pending_generation, pending_request)| {
                pending_generation == generation && pending_request == request
            })
            || self
                .rendered_frame
                .as_ref()
                .is_some_and(|(rendered, _)| *rendered == request)
            || self
                .failed_render
                .is_some_and(|(failed_generation, failed_request)| {
                    failed_generation == generation && failed_request == request
                })
        {
            return;
        }
        let Some(renderer) = &self.renderer else {
            return;
        };
        match renderer.submit(RenderJob {
            generation,
            request,
            plan,
            paths,
        }) {
            Ok(()) => {
                self.pending_render = Some((generation, request));
                ctx.request_repaint();
            },
            Err(beacon_playback::RenderWorkerError::Busy) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            },
            Err(error) => self.error = Some(format!("Preview render failed: {error}")),
        }
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let active_id = self.export_queue.active_id();
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.export_rx {
            loop {
                match rx.try_recv() {
                    Ok(event) => events.push(event),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    },
                }
            }
        }
        for event in events {
            match event {
                ExportEvent::Progress { job_id, progress } => {
                    let _ = self.export_queue.set_progress(job_id, progress);
                },
                ExportEvent::Finished { job_id, result } => {
                    self.export_rx = None;
                    self.export_cancel = None;
                    match result {
                        Ok(report) => {
                            let _ = self.export_queue.complete(job_id);
                            self.export_projects.remove(&job_id);
                            self.status = format!(
                                "Exported {} frames to {}",
                                report.frames,
                                report.output.display()
                            );
                            self.error = None;
                        },
                        Err(ExportRunError::Cancelled) => {
                            let _ = self.export_queue.cancel(job_id);
                            self.status = "Export cancelled.".to_owned();
                        },
                        Err(error) => {
                            let _ = self.export_queue.fail(job_id, error.to_string());
                            self.error = Some(format!("Export failed: {error}"));
                        },
                    }
                    self.start_next_export();
                },
            }
        }
        if disconnected && self.export_rx.is_some() {
            if let Some(job_id) = active_id {
                let _ = self
                    .export_queue
                    .fail(job_id, "the export worker stopped unexpectedly");
            }
            self.export_rx = None;
            self.export_cancel = None;
            self.error = Some("Export failed: the export worker stopped unexpectedly".to_owned());
            self.start_next_export();
        }
        if self.export_rx.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn start_export(&mut self) {
        if self.backend.is_none() {
            self.error = Some("The FFmpeg backend is unavailable.".to_owned());
            return;
        }
        let default_name = self
            .project_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|name| name.to_str())
            .map_or_else(
                || "beacon-export.mp4".to_owned(),
                |name| format!("{name}.mp4"),
            );
        let Some(mut output) = rfd::FileDialog::new()
            .add_filter("MP4 video", &["mp4"])
            .set_file_name(default_name)
            .save_file()
        else {
            return;
        };
        if output.extension().is_none() {
            output.set_extension("mp4");
        }
        let settings = match ExportPreset::h264_source(self.editor.project()) {
            Ok(preset) => preset.settings,
            Err(error) => {
                self.error = Some(format!("Export settings: {error}"));
                return;
            },
        };
        let job_id = match self.export_queue.enqueue(output.clone(), settings) {
            Ok(id) => id,
            Err(error) => {
                self.error = Some(format!("Export queue: {error}"));
                return;
            },
        };
        self.export_projects
            .insert(job_id, self.editor.project().clone());
        self.export_queue_open = true;
        self.status = format!("Queued export to {}", output.display());
        self.error = None;
        self.start_next_export();
    }

    fn start_next_export(&mut self) {
        if self.export_rx.is_some() {
            return;
        }
        let Some(job) = self.export_queue.next_queued().cloned() else {
            return;
        };
        let job_id = job.id();
        let Some(project) = self.export_projects.get(&job_id).cloned() else {
            let _ = self
                .export_queue
                .fail(job_id, "the project snapshot is missing");
            self.error = Some("Export failed: the project snapshot is missing.".to_owned());
            return;
        };
        let Some(backend) = self.backend.clone() else {
            let _ = self
                .export_queue
                .fail(job_id, "the FFmpeg backend is unavailable");
            self.error = Some("The FFmpeg backend is unavailable.".to_owned());
            return;
        };
        if let Err(error) = self.export_queue.start(job_id) {
            self.error = Some(format!("Export queue: {error}"));
            return;
        }
        self.stop_playback();
        let output = job.output().to_path_buf();
        let settings = job.settings();
        let paths = media_paths_for(&project);
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let thread_output = output.clone();
        let spawned = thread::Builder::new()
            .name("beacon-export".to_owned())
            .spawn(move || {
                let frame_source = MediaFrameSource::new(Arc::clone(&backend), paths.clone());
                let audio_source = MediaAudioSource::new(backend, paths);
                let progress_tx = tx.clone();
                let mut progress = move |value| {
                    let _ = progress_tx.send(ExportEvent::Progress {
                        job_id,
                        progress: value,
                    });
                };
                let result = export_project(
                    &project,
                    &settings,
                    &thread_output,
                    frame_source,
                    audio_source,
                    &mut progress,
                    &thread_cancel,
                );
                let _ = tx.send(ExportEvent::Finished { job_id, result });
            });
        match spawned {
            Ok(_) => {
                self.export_rx = Some(rx);
                self.export_cancel = Some(cancel);
                self.error = None;
                self.status = format!("Exporting to {}", output.display());
            },
            Err(error) => {
                let _ = self
                    .export_queue
                    .fail(job_id, format!("failed to start export worker: {error}"));
                self.error = Some(format!("Failed to start export: {error}"));
            },
        }
    }

    fn cancel_export(&mut self) {
        if let Some(cancel) = &self.export_cancel {
            cancel.store(true, Ordering::Relaxed);
            self.status = "Cancelling export…".to_owned();
        }
    }

    fn history_window(&mut self, ctx: &egui::Context) {
        if !self.history_open {
            return;
        }
        let history = self.editor.history();
        let mut open = self.history_open;
        let mut undo_requested = false;
        let mut redo_requested = false;
        let mut undo_to = None;
        let mut redo_to = None;
        egui::Window::new("History")
            .open(&mut open)
            .default_width(440.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!history.undo().is_empty(), egui::Button::new("Undo"))
                        .clicked()
                    {
                        undo_requested = true;
                    }
                    if ui
                        .add_enabled(!history.redo().is_empty(), egui::Button::new("Redo"))
                        .clicked()
                    {
                        redo_requested = true;
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} undo · {} redo",
                            history.undo().len(),
                            history.redo().len()
                        ))
                        .small()
                        .color(TEXT_DIM),
                    );
                });
                ui.separator();
                if history.is_empty() {
                    ui.label(RichText::new("No edits recorded.").color(TEXT_DIM));
                    return;
                }
                ui.label(RichText::new("Undo stack").strong());
                if history.undo().is_empty() {
                    ui.label(RichText::new("Nothing to undo.").small().color(TEXT_DIM));
                }
                for (index, entry) in history.undo().iter().enumerate().rev() {
                    let commands = if entry.commands() == 1 {
                        "1 command".to_owned()
                    } else {
                        format!("{} commands", entry.commands())
                    };
                    if ui
                        .selectable_label(
                            false,
                            RichText::new(format!("{commands} · {}", entry.summary())).small(),
                        )
                        .on_hover_text("Undo this entry and every newer entry")
                        .clicked()
                    {
                        undo_to = Some(index);
                    }
                }
                ui.separator();
                ui.label(RichText::new("Redo stack").strong());
                if history.redo().is_empty() {
                    ui.label(RichText::new("Nothing to redo.").small().color(TEXT_DIM));
                }
                for (index, entry) in history.redo().iter().enumerate().rev() {
                    let commands = if entry.commands() == 1 {
                        "1 command".to_owned()
                    } else {
                        format!("{} commands", entry.commands())
                    };
                    if ui
                        .selectable_label(
                            false,
                            RichText::new(format!("{commands} · {}", entry.summary())).small(),
                        )
                        .on_hover_text("Redo up to this entry")
                        .clicked()
                    {
                        redo_to = Some(index);
                    }
                }
            });
        self.history_open = open;
        if undo_requested {
            self.undo();
        } else if redo_requested {
            self.redo();
        } else if let Some(depth) = undo_to {
            self.undo_to_depth(depth);
        } else if let Some(depth) = redo_to {
            self.redo_to_depth(depth);
        }
    }

    fn export_queue_window(&mut self, ctx: &egui::Context) {
        if !self.export_queue_open {
            return;
        }
        let mut open = self.export_queue_open;
        egui::Window::new("Export queue")
            .open(&mut open)
            .default_width(540.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} pending · {} finished",
                        self.export_queue.pending_count(),
                        self.export_queue.finished_count()
                    ));
                    if ui
                        .add_enabled(
                            self.export_queue.finished_count() > 0,
                            egui::Button::new("Clear finished"),
                        )
                        .clicked()
                    {
                        for id in self.export_queue.clear_finished() {
                            self.export_projects.remove(&id);
                        }
                    }
                });
                ui.separator();
                if self.export_queue.jobs().is_empty() {
                    ui.label(RichText::new("No exports queued.").color(TEXT_DIM));
                    return;
                }
                let active = self.export_queue.active_id();
                let jobs = self
                    .export_queue
                    .jobs()
                    .iter()
                    .rev()
                    .map(|job| (job.id(), job.output().to_path_buf(), job.state().clone()))
                    .collect::<Vec<_>>();
                for (id, output, state) in jobs {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            let short = id.to_string();
                            ui.label(
                                RichText::new(&short[..short.len().min(8)])
                                    .monospace()
                                    .small()
                                    .color(TEXT_DIM),
                            );
                            ui.label(
                                output
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or("export"),
                            );
                            ui.label(
                                RichText::new(export_state_label(&state))
                                    .color(export_state_color(&state)),
                            );
                        });
                        match &state {
                            beacon_export::ExportState::Running { progress } => {
                                ui.add(
                                    egui::ProgressBar::new(*progress)
                                        .show_percentage()
                                        .desired_width(360.0),
                                );
                                if active == Some(id) && ui.button("Cancel export").clicked() {
                                    self.cancel_export();
                                }
                            },
                            beacon_export::ExportState::Queued => {
                                if ui.button("Cancel").clicked() {
                                    let _ = self.export_queue.cancel(id);
                                }
                            },
                            beacon_export::ExportState::Failed { message } => {
                                ui.label(RichText::new(message).small().color(TEXT_DIM));
                                if ui.button("Retry").clicked() {
                                    let _ = self.export_queue.retry(id);
                                    self.start_next_export();
                                }
                            },
                            beacon_export::ExportState::Cancelled => {
                                if ui.button("Retry").clicked() {
                                    let _ = self.export_queue.retry(id);
                                    self.start_next_export();
                                }
                            },
                            beacon_export::ExportState::Completed { output } => {
                                ui.label(
                                    RichText::new(output.display().to_string())
                                        .small()
                                        .color(TEXT_DIM),
                                );
                            },
                        }
                        if state.is_finished()
                            && active != Some(id)
                            && ui.button("Remove").clicked()
                            && self.export_queue.remove(id).is_ok()
                        {
                            self.export_projects.remove(&id);
                        }
                    });
                }
            });
        self.export_queue_open = open;
    }

    fn new_project(&mut self) {
        match Project::new("Untitled", ProjectSettings::default()) {
            Ok(project) => {
                self.editor.replace_project(project);
                self.project_path = None;
                self.clear_media_cache();
                self.reset_view();
                self.status = "Created a new project.".to_owned();
                self.error = None;
            },
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn asset_in_use(&self, asset_id: AssetId) -> bool {
        self.editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .any(|clip| clip.asset_id() == asset_id)
    }

    fn forget_asset_cache(&mut self, asset_id: AssetId) {
        self.thumbnails.remove(&asset_id);
        self.waveforms.remove(&asset_id);
    }

    fn clear_media_cache(&mut self) {
        self.pending_imports.clear();
        self.thumbnails.clear();
        self.waveforms.clear();
        self.invalidate_preview();
    }

    fn open_project(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Beacon project", &["json"])
            .pick_file()
        else {
            return;
        };
        self.open_project_path(path);
    }

    fn open_project_path(&mut self, path: PathBuf) {
        match Project::load(&path) {
            Ok(project) => {
                self.editor.replace_project(project);
                self.clear_media_cache();
                self.reset_view();
                self.status = format!("Opened {}", path.display());
                self.project_path = Some(path);
                self.error = None;
                self.submit_cached_media_jobs();
            },
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn submit_cached_media_jobs(&mut self) {
        let assets = self
            .editor
            .project()
            .media()
            .iter()
            .map(|asset| {
                (
                    asset.id(),
                    asset.path().to_owned(),
                    asset.kind(),
                    asset.audio().is_some(),
                )
            })
            .filter(|(_, path, _, _)| path.is_file())
            .collect::<Vec<_>>();
        for (asset_id, path, kind, has_audio) in assets {
            self.submit_media_jobs(asset_id, path, kind, has_audio);
        }
    }

    fn save_project(&mut self) {
        let path = self
            .project_path
            .clone()
            .or_else(|| self.choose_save_path());
        if let Some(path) = path {
            self.save_project_path(path);
        }
    }

    fn save_project_as(&mut self) {
        if let Some(path) = self.choose_save_path() {
            self.save_project_path(path);
        }
    }

    fn choose_save_path(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .add_filter("Beacon project", &["json"])
            .set_file_name("beacon-project.json")
            .save_file()
    }

    fn save_project_path(&mut self, path: PathBuf) {
        match self.editor.project().save(&path) {
            Ok(()) => {
                self.editor.mark_saved();
                self.status = format!("Saved {}", path.display());
                self.project_path = Some(path);
                self.error = None;
            },
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn import_media(&mut self) {
        if self.worker.is_none() {
            self.error = Some(
                "Media import requires FFmpeg. Install `ffmpeg` and `ffprobe`, then restart Beacon."
                    .to_owned(),
            );
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Media",
                &[
                    "mp4", "mov", "mkv", "webm", "avi", "m4v", "mp3", "wav", "flac", "aac", "ogg",
                    "m4a", "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff",
                ],
            )
            .pick_file()
        else {
            return;
        };
        let asset_id = AssetId::new();
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Imported media")
            .to_owned();
        self.pending_imports.insert(
            asset_id,
            PendingImport {
                name,
                path: path.clone(),
            },
        );
        let Some(worker) = &self.worker else {
            return;
        };
        match worker.submit(MediaJob::Probe {
            asset_id,
            path: path.clone(),
        }) {
            Ok(()) => {
                self.status = format!("Probing {}…", path.display());
                self.error = None;
            },
            Err(error) => {
                self.pending_imports.remove(&asset_id);
                self.error = Some(error.to_string());
            },
        }
    }

    fn submit_media_jobs(
        &mut self,
        asset_id: AssetId,
        path: PathBuf,
        kind: MediaKind,
        has_audio: bool,
    ) {
        let Some(worker) = &self.worker else {
            return;
        };
        if kind.is_visual()
            && let Err(error) = worker.submit(MediaJob::Thumbnail {
                asset_id,
                path: path.clone(),
                at_seconds: 0.0,
                max_width: 320,
            })
        {
            self.error = Some(error.to_string());
            return;
        }
        if has_audio
            && let Err(error) = worker.submit(MediaJob::Waveform {
                asset_id,
                path,
                buckets: 256,
            })
        {
            self.error = Some(error.to_string());
        }
    }

    fn poll_media_events(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        if let Some(worker) = &self.worker {
            while let Some(event) = worker.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            self.handle_media_event(event, ctx);
        }
    }

    fn handle_media_event(&mut self, event: MediaEvent, ctx: &egui::Context) {
        match event {
            MediaEvent::Probed { asset_id, result } => {
                let Some(pending) = self.pending_imports.remove(&asset_id) else {
                    return;
                };
                match result {
                    Ok(info) => {
                        let frame_rate = self.editor.project().settings().frame_rate();
                        match info.to_asset(
                            asset_id,
                            pending.name,
                            pending.path.clone(),
                            frame_rate,
                        ) {
                            Ok(asset) => {
                                let name = asset.name().to_owned();
                                let kind = asset.kind();
                                let has_audio = asset.audio().is_some();
                                self.apply(Command::AddMediaAsset { asset });
                                if self.error.is_none() {
                                    self.submit_media_jobs(asset_id, pending.path, kind, has_audio);
                                    self.status = format!("Imported {name}");
                                }
                            },
                            Err(error) => self.error = Some(error.to_string()),
                        }
                    },
                    Err(error) => {
                        self.error = Some(format!(
                            "Failed to probe {}: {error}",
                            pending.path.display()
                        ));
                    },
                }
            },
            MediaEvent::ThumbnailReady { asset_id, result } => match result {
                Ok(thumbnail) => {
                    let resolution = thumbnail.resolution();
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [resolution.width() as usize, resolution.height() as usize],
                        thumbnail.rgba(),
                    );
                    let texture = ctx.load_texture(
                        format!("beacon-thumbnail-{asset_id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.thumbnails.insert(asset_id, texture);
                },
                Err(error) => self.error = Some(format!("Thumbnail failed: {error}")),
            },
            MediaEvent::PreviewFrameReady { .. } => {},
            MediaEvent::WaveformReady { asset_id, result } => match result {
                Ok(waveform) => {
                    self.waveforms.insert(asset_id, waveform);
                },
                Err(error) => self.error = Some(format!("Waveform failed: {error}")),
            },
        }
    }

    fn playback_bounds(&self) -> (Frame, Frame) {
        let duration = self.editor.project().timeline().duration();
        self.editor
            .project()
            .timeline()
            .work_range()
            .map_or((Frame::ZERO, duration), |range| {
                let end = range.end().min(duration);
                (range.start().min(end), end)
            })
    }

    #[cfg(test)]
    fn wrap_playback(&self, next: Frame) -> (Frame, bool) {
        let (start, end) = self.playback_bounds();
        if next >= end {
            if self.looping && end > start {
                (start, true)
            } else {
                (end, false)
            }
        } else {
            (next, true)
        }
    }

    fn toggle_playback(&mut self) {
        if self.playing {
            self.stop_playback();
            return;
        }
        let (start, end) = self.playback_bounds();
        if start >= end {
            self.status = "There is no timeline range to play.".to_owned();
            return;
        }
        if self.playhead < start || self.playhead >= end {
            self.playhead = start;
        }
        let audio = if self.has_audio_tracks()
            && let Some(backend) = self.backend.clone()
        {
            match AudioOutput::start(
                self.editor.project(),
                backend,
                self.media_paths(),
                start,
                end,
                self.playhead,
                self.looping,
            ) {
                Ok(audio) => Some(audio),
                Err(error) => {
                    self.status = format!("Playing video without audio: {error}");
                    None
                },
            }
        } else {
            None
        };
        let frame_rate = self.editor.project().settings().frame_rate();
        self.clock = PlaybackClock::new(frame_rate);
        self.clock.start(
            self.playhead,
            TimeRange::new(start, end),
            self.looping,
            Instant::now(),
        );
        self.playing = true;
        match audio {
            Some(mut output) => match output.play() {
                Ok(()) => self.audio_output = Some(output),
                Err(error) => {
                    output.stop();
                    self.status = format!("Playing video without audio: {error}");
                },
            },
            None => self.audio_output = None,
        }
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let now = Instant::now();
        let position = match &self.audio_output {
            Some(audio) => {
                self.audio_levels = audio.levels();
                audio.position(now)
            },
            None => {
                self.audio_levels = AudioLevels::default();
                self.clock.position(now)
            },
        };
        self.playhead = position.frame;
        if !position.playing {
            self.playing = false;
            self.audio_levels = AudioLevels::default();
            if let Some(mut audio) = self.audio_output.take() {
                audio.stop();
            }
            self.clock.stop(now);
        }
        ctx.request_repaint();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        if escape {
            if self.drag.is_some() {
                self.drag = None;
            } else {
                self.clear_selection();
                self.selected_transition = None;
            }
        }
        if self.drag.is_some() {
            return;
        }

        let (
            space,
            left,
            right,
            delete,
            backspace,
            delete_range,
            undo,
            redo,
            copy,
            cut,
            paste,
            split,
            duplicate,
            marker,
            set_in,
            set_out,
            roll,
            ripple_trim,
            loop_toggle,
            previous_marker,
            next_marker,
            previous_clip,
            next_clip,
            home,
            select_all,
            modifiers,
        ) = ctx.input(|input| {
            let command = input.modifiers.command;
            let shift = input.modifiers.shift;
            (
                input.key_pressed(egui::Key::Space),
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                !shift && input.key_pressed(egui::Key::Delete),
                !shift && input.key_pressed(egui::Key::Backspace),
                shift
                    && (input.key_pressed(egui::Key::Delete)
                        || input.key_pressed(egui::Key::Backspace)),
                command && !shift && input.key_pressed(egui::Key::Z),
                command
                    && ((shift && input.key_pressed(egui::Key::Z))
                        || input.key_pressed(egui::Key::Y)),
                command && !shift && input.key_pressed(egui::Key::C),
                command && !shift && input.key_pressed(egui::Key::X),
                command && !shift && input.key_pressed(egui::Key::V),
                !command && input.key_pressed(egui::Key::S),
                command && input.key_pressed(egui::Key::D),
                !command && input.key_pressed(egui::Key::M),
                !command && input.key_pressed(egui::Key::I),
                !command && input.key_pressed(egui::Key::O),
                !command && !shift && input.key_pressed(egui::Key::R),
                !command && shift && input.key_pressed(egui::Key::R),
                !command && input.key_pressed(egui::Key::L),
                !command && input.key_pressed(egui::Key::Comma),
                !command && input.key_pressed(egui::Key::Period),
                !command && input.key_pressed(egui::Key::OpenBracket),
                !command && input.key_pressed(egui::Key::CloseBracket),
                input.key_pressed(egui::Key::Home),
                command && !shift && input.key_pressed(egui::Key::A),
                input.modifiers,
            )
        });

        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if select_all {
            self.select_all_clips();
        }
        if copy {
            self.copy_selected();
        }
        if cut {
            self.cut_selected();
        }
        if paste {
            self.paste_clip();
        }
        if space {
            self.toggle_playback();
        }
        if home {
            if self.playing {
                self.stop_playback();
            }
            self.playhead = Frame::ZERO;
        }
        if left || right {
            if self.playing {
                self.stop_playback();
            }
            let step = if modifiers.shift {
                Frame::from_seconds(1.0, self.editor.project().settings().frame_rate())
            } else {
                Frame::new(1)
            };
            if left {
                self.playhead = self.playhead.saturating_sub(step);
            } else {
                self.playhead = self
                    .playhead
                    .saturating_add(step)
                    .min(self.editor.project().timeline().duration());
            }
        }
        if split {
            self.split_selected();
        }
        if duplicate {
            self.duplicate_selected();
        }
        if delete || backspace {
            if self.selection_count() > 0 {
                self.delete_selected();
            } else if let Some(selection) = self.selected_transition {
                self.apply(Command::RemoveTransition {
                    track_id: selection.track_id,
                    transition_id: selection.transition_id,
                });
            }
        }
        if delete_range {
            self.ripple_delete_range();
        }
        if marker {
            self.add_marker_at_playhead();
        }
        if set_in {
            self.set_in_point();
        }
        if set_out {
            self.set_out_point();
        }
        if roll {
            self.roll_with_next();
        }
        if ripple_trim {
            self.ripple_trim_selected();
        }
        if loop_toggle {
            self.looping = !self.looping;
            if self.playing {
                self.stop_playback();
                self.toggle_playback();
            }
        }
        if previous_marker {
            self.jump_to_previous_marker();
        }
        if next_marker {
            self.jump_to_next_marker();
        }
        if previous_clip {
            self.select_adjacent_clip(false);
        }
        if next_clip {
            self.select_adjacent_clip(true);
        }
    }

    fn selected_clip_data(&self) -> Option<ClipData> {
        let selection = self.selected?;
        let (track, clip) = self
            .editor
            .project()
            .timeline()
            .find_clip(selection.clip_id)?;
        if track.id() != selection.track_id {
            return None;
        }
        Some(ClipData {
            track_id: track.id(),
            clip_id: clip.id(),
            track_name: track.name().to_owned(),
            track_kind: track.kind(),
            name: clip.name().to_owned(),
            range: clip.range(),
            source_start: clip.source_start(),
            enabled: clip.enabled(),
            effects: clip.effects().to_vec(),
        })
    }

    fn selected_transition_data(&self) -> Option<TransitionData> {
        let selection = self.selected_transition?;
        let track = self.editor.project().timeline().track(selection.track_id)?;
        let transition = track.transition(selection.transition_id)?;
        let (left, right) = track.transition_clips(transition)?;
        Some(TransitionData {
            track_id: track.id(),
            transition_id: transition.id(),
            kind: transition.kind(),
            duration: transition.duration(),
            max_duration: left.range().duration().min(right.source_start()),
            left_name: left.name().to_owned(),
            right_name: right.name().to_owned(),
        })
    }

    fn transition_candidate(&self, clip: &ClipData) -> Option<TransitionCandidate> {
        let track = self.editor.project().timeline().track(clip.track_id)?;
        let kind = match track.kind() {
            TrackKind::Video => TransitionKind::CrossDissolve,
            TrackKind::Audio => TransitionKind::AudioCrossfade,
            TrackKind::Subtitle => return None,
        };
        let right = track
            .clips()
            .iter()
            .find(|candidate| candidate.range().start() == clip.range.end())?;
        if track.transition_between(clip.clip_id, right.id()).is_some() {
            return None;
        }
        let max_duration = clip.range.duration().min(right.source_start());
        if max_duration < Frame::new(2) {
            return None;
        }
        let duration = max_duration.min(Frame::new(12));
        Some(TransitionCandidate {
            kind,
            right_clip_id: right.id(),
            duration,
            max_duration,
        })
    }

    fn add_asset_to_timeline(&mut self, asset: &MediaAsset) {
        let kind = if asset.kind() == MediaKind::Audio {
            TrackKind::Audio
        } else {
            TrackKind::Video
        };
        let existing = self
            .editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .find(|track| track.kind() == kind)
            .map(|track| (track.id(), track.duration()));
        let (track_id, start) = if let Some(existing) = existing {
            existing
        } else {
            let name = match kind {
                TrackKind::Audio => "Audio",
                TrackKind::Subtitle => "Subtitle",
                TrackKind::Video => "Video",
            };
            self.apply(Command::AddTrack {
                name: name.to_owned(),
                kind,
            });
            let Some(track) = self
                .editor
                .project()
                .timeline()
                .tracks()
                .iter()
                .find(|track| track.kind() == kind)
            else {
                return;
            };
            (track.id(), track.duration())
        };
        let duration = asset
            .duration()
            .filter(|duration| !duration.is_zero())
            .unwrap_or(Frame::new(90));
        self.apply(Command::AddClip {
            track_id,
            asset_id: asset.id(),
            name: asset.name().to_owned(),
            start,
            duration,
            source_start: Frame::ZERO,
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Beacon");
            ui.label(RichText::new("video editor").small().color(TEXT_DIM));
            ui.separator();
            if ui.button("New").clicked() {
                self.new_project();
            }
            if ui.button("Open").clicked() {
                self.open_project();
            }
            if ui.button("Save").clicked() {
                self.save_project();
            }
            if ui.button("Save as").clicked() {
                self.save_project_as();
            }
            let active_progress = self.export_queue.active().map(|job| job.state().progress());
            let export_label = if active_progress.is_some() {
                "Add export…"
            } else {
                "Export…"
            };
            if ui.button(export_label).clicked() {
                self.start_export();
            }
            if active_progress.is_some() {
                if ui.button("Cancel export").clicked() {
                    self.cancel_export();
                }
                if let Some(progress) = active_progress {
                    ui.label(
                        RichText::new(format!("Export {:.0}%", progress * 100.0))
                            .small()
                            .color(TEXT_DIM),
                    );
                }
            }
            let pending = self.export_queue.pending_count();
            if ui.button(format!("Queue ({pending})")).clicked() {
                self.export_queue_open = true;
            }
            ui.separator();
            let can_undo = self.editor.can_undo();
            let can_redo = self.editor.can_redo();
            if ui
                .add_enabled(can_undo, egui::Button::new("Undo"))
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("Redo"))
                .clicked()
            {
                self.redo();
            }
            if ui
                .button("History")
                .on_hover_text("Show undo and redo stacks")
                .clicked()
            {
                self.history_open = true;
            }
            ui.separator();
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .clicked()
            {
                self.toggle_playback();
            }
            if ui
                .selectable_label(self.looping, "Loop")
                .on_hover_text("Loop playback within the work range (L)")
                .clicked()
            {
                self.looping = !self.looping;
                if self.playing {
                    self.stop_playback();
                    self.toggle_playback();
                }
            }
            ui.label(
                RichText::new(self.timecode(self.playhead))
                    .monospace()
                    .size(13.0),
            );
            ui.separator();
            let project_label = self.project_path.as_ref().map_or_else(
                || "unsaved project".to_owned(),
                |path| path.display().to_string(),
            );
            ui.label(RichText::new(project_label).small().color(TEXT_DIM));
            if self.editor.is_dirty() {
                ui.colored_label(Color32::from_rgb(232, 182, 86), "● unsaved");
            }
        });
    }

    fn media_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Media bin");
        ui.label(
            RichText::new(format!(
                "{} assets · {} tracks",
                self.editor.project().media().len(),
                self.editor.project().timeline().tracks().len()
            ))
            .color(TEXT_DIM),
        );
        ui.separator();
        if ui.button("Import media…").clicked() {
            self.import_media();
        }
        ui.separator();

        let assets = self
            .editor
            .project()
            .media()
            .iter()
            .cloned()
            .collect::<Vec<_>>();
        if assets.is_empty() {
            ui.label("No media imported.");
        }
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                for asset in assets {
                    let thumbnail = self.thumbnails.get(&asset.id()).cloned();
                    let waveform = self.waveforms.get(&asset.id()).cloned();
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(asset.kind().label()).strong().color(ACCENT));
                            ui.label(asset.name());
                        });
                        if let Some(texture) = &thumbnail {
                            ui.add(egui::Image::new((texture.id(), vec2(160.0, 90.0))));
                        }
                        if let Some(waveform) = &waveform {
                            paint_waveform(ui, waveform.peaks());
                        }
                        ui.label(
                            RichText::new(asset.path().display().to_string())
                                .small()
                                .color(TEXT_DIM),
                        );
                        let duration = asset.duration().map_or_else(
                            || "duration unknown".to_owned(),
                            |value| format!("{} frames", value.get()),
                        );
                        let details = match (asset.resolution(), asset.source_frame_rate()) {
                            (Some(resolution), Some(rate)) => format!(
                                "{}×{} · {:.3} fps · {duration}",
                                resolution.width(),
                                resolution.height(),
                                rate.fps()
                            ),
                            (Some(resolution), None) => format!(
                                "{}×{} · {duration}",
                                resolution.width(),
                                resolution.height()
                            ),
                            _ => duration,
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(details).small().color(TEXT_DIM));
                            if ui.small_button("Add to timeline").clicked() {
                                self.add_asset_to_timeline(&asset);
                            }
                            let in_use = self.asset_in_use(asset.id());
                            if ui
                                .add_enabled(!in_use, egui::Button::new("Remove"))
                                .on_hover_text(if in_use {
                                    "Remove all clips using this asset first."
                                } else {
                                    "Remove this unused asset from the project."
                                })
                                .clicked()
                            {
                                let asset_id = asset.id();
                                if self.apply(Command::RemoveMediaAsset { asset_id }).is_some() {
                                    self.forget_asset_cache(asset_id);
                                }
                            }
                        });
                    });
                }
            });

        ui.separator();
        ui.heading("Tracks");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.new_track_name).desired_width(110.0));
            ui.selectable_value(&mut self.new_track_kind, TrackKind::Video, "Video");
            ui.selectable_value(&mut self.new_track_kind, TrackKind::Audio, "Audio");
            ui.selectable_value(&mut self.new_track_kind, TrackKind::Subtitle, "Sub");
            if ui.button("Add").clicked() {
                let name = self.new_track_name.trim().to_owned();
                if name.is_empty() {
                    self.error = Some("Track name must not be empty.".to_owned());
                } else {
                    self.apply(Command::AddTrack {
                        name,
                        kind: self.new_track_kind,
                    });
                }
            }
        });
        let tracks = self.editor.project().timeline().tracks().to_vec();
        let track_count = tracks.len();
        for (index, track) in tracks.into_iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} · {}", track.name(), track.kind().label()))
                        .small()
                        .color(TEXT_DIM),
                );
                ui.label(
                    RichText::new(format!("{} clips", track.clips().len()))
                        .small()
                        .color(TEXT_DIM),
                );
                let track_id = track.id();
                if ui
                    .add_enabled(index > 0, egui::Button::new("↑"))
                    .on_hover_text("Move track up")
                    .clicked()
                {
                    self.apply(Command::MoveTrack {
                        track_id,
                        new_index: index - 1,
                    });
                }
                if ui
                    .add_enabled(index + 1 < track_count, egui::Button::new("↓"))
                    .on_hover_text("Move track down")
                    .clicked()
                {
                    self.apply(Command::MoveTrack {
                        track_id,
                        new_index: index + 1,
                    });
                }
                if ui
                    .selectable_label(track.muted(), "M")
                    .on_hover_text("Mute track")
                    .clicked()
                {
                    self.apply(Command::SetTrackMuted {
                        track_id,
                        muted: !track.muted(),
                    });
                }
                if ui
                    .selectable_label(track.solo(), "S")
                    .on_hover_text("Solo track")
                    .clicked()
                {
                    self.apply(Command::SetTrackSolo {
                        track_id,
                        solo: !track.solo(),
                    });
                }
                if ui
                    .selectable_label(track.locked(), "L")
                    .on_hover_text("Lock track against edits")
                    .clicked()
                {
                    self.apply(Command::SetTrackLocked {
                        track_id,
                        locked: !track.locked(),
                    });
                }
            });
        }

        ui.separator();
        ui.heading("Markers");
        let markers = self.editor.project().timeline().markers().to_vec();
        if markers.is_empty() {
            ui.label(RichText::new("No markers. Press M to add one.").color(TEXT_DIM));
        }
        for marker in markers {
            ui.horizontal(|ui| {
                let marker_id = marker.id();
                if ui
                    .button(
                        RichText::new("●")
                            .color(theme::marker_color(marker.color()))
                            .size(16.0),
                    )
                    .on_hover_text(format!(
                        "Color: {} (click to cycle)",
                        marker.color().label()
                    ))
                    .clicked()
                {
                    self.apply(Command::SetMarkerColor {
                        marker_id,
                        color: marker.color().next(),
                    });
                }
                let editing = self
                    .marker_name_edit
                    .as_ref()
                    .is_some_and(|(id, _)| *id == marker_id);
                if editing {
                    let mut name = self
                        .marker_name_edit
                        .as_ref()
                        .map_or_else(|| marker.name().to_owned(), |(_, name)| name.clone());
                    let response =
                        ui.add(egui::TextEdit::singleline(&mut name).desired_width(140.0));
                    if response.changed() {
                        self.marker_name_edit = Some((marker_id, name.clone()));
                    }
                    let commit = response.lost_focus()
                        || (response.has_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                    if commit {
                        let trimmed = name.trim();
                        if !trimmed.is_empty() && trimmed != marker.name() {
                            self.apply(Command::RenameMarker {
                                marker_id,
                                name: trimmed.to_owned(),
                            });
                        }
                        self.marker_name_edit = None;
                    }
                    if ui.small_button("Cancel").clicked() {
                        self.marker_name_edit = None;
                    }
                } else {
                    if ui.small_button(marker.name()).clicked() {
                        if self.playing {
                            self.stop_playback();
                        }
                        self.playhead = marker.frame();
                    }
                    if ui.small_button("Rename").clicked() {
                        self.marker_name_edit = Some((marker_id, marker.name().to_owned()));
                    }
                }
                ui.label(
                    RichText::new(self.timecode(marker.frame()))
                        .small()
                        .monospace()
                        .color(TEXT_DIM),
                );
                if ui.small_button("Remove").clicked() {
                    self.remove_marker(marker.id());
                    if self
                        .marker_name_edit
                        .as_ref()
                        .is_some_and(|(id, _)| *id == marker_id)
                    {
                        self.marker_name_edit = None;
                    }
                }
            });
        }
    }

    fn inspector_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Inspector");
        ui.separator();
        let selection_count = self.selection_count();
        if selection_count > 1 {
            let selections = self.selection_list();
            let names = selections
                .iter()
                .filter_map(|selection| {
                    self.editor
                        .project()
                        .timeline()
                        .clip(selection.track_id, selection.clip_id)
                        .map(|clip| clip.name().to_owned())
                })
                .collect::<Vec<_>>();
            let total_frames = selections
                .iter()
                .filter_map(|selection| {
                    self.editor
                        .project()
                        .timeline()
                        .clip(selection.track_id, selection.clip_id)
                        .map(|clip| clip.range().duration().get())
                })
                .sum::<u64>();
            ui.heading(format!("{selection_count} clips selected"));
            ui.label(
                RichText::new(format!("{total_frames} frames total"))
                    .small()
                    .color(TEXT_DIM),
            );
            ui.label(RichText::new(names.join(", ")).small().color(TEXT_DIM));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() {
                    self.delete_selected();
                }
                if ui.button("Duplicate").clicked() {
                    self.duplicate_selected();
                }
                if ui.button("Copy").clicked() {
                    self.copy_selected();
                }
            });
            return;
        }
        if let Some(data) = self.selected_transition_data() {
            ui.heading("Transition");
            ui.label(RichText::new(data.kind.label()).color(TEXT_DIM));
            ui.label(format!("{} → {}", data.left_name, data.right_name));
            ui.add_space(4.0);
            let mut duration = data.duration.get();
            let max = data.max_duration.get().max(2);
            let response = ui.add(
                egui::DragValue::new(&mut duration)
                    .range(2..=max)
                    .speed(1.0)
                    .suffix(" frames"),
            );
            if response.changed() {
                self.apply(Command::SetTransitionDuration {
                    track_id: data.track_id,
                    transition_id: data.transition_id,
                    duration: Frame::new(duration),
                });
            }
            ui.label(
                RichText::new(format!("Maximum {} frames", data.max_duration.get()))
                    .small()
                    .color(TEXT_DIM),
            );
            ui.add_space(6.0);
            if ui.button("Remove transition").clicked() {
                self.apply(Command::RemoveTransition {
                    track_id: data.track_id,
                    transition_id: data.transition_id,
                });
            }
            return;
        }
        if let Some(data) = self.selected_clip_data() {
            let editing_name = self
                .clip_name_edit
                .as_ref()
                .is_some_and(|(clip_id, _)| *clip_id == data.clip_id);
            let mut name = if editing_name {
                self.clip_name_edit
                    .as_ref()
                    .map_or_else(|| data.name.clone(), |(_, name)| name.clone())
            } else {
                data.name.clone()
            };
            let response = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .desired_width(f32::INFINITY)
                    .hint_text("Clip name"),
            );
            if response.changed() {
                self.clip_name_edit = Some((data.clip_id, name.clone()));
            }
            if response.lost_focus()
                || (response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
            {
                let trimmed = name.trim();
                if !trimmed.is_empty() && trimmed != data.name {
                    self.apply(Command::RenameClip {
                        track_id: data.track_id,
                        clip_id: data.clip_id,
                        name: trimmed.to_owned(),
                    });
                }
                self.clip_name_edit = None;
            }
            ui.label(
                RichText::new(format!("{} · {}", data.track_name, data.track_kind.label()))
                    .color(TEXT_DIM),
            );
            ui.add_space(4.0);
            ui.label(format!(
                "Timeline  {} → {}",
                self.timecode(data.range.start()),
                self.timecode(data.range.end())
            ));
            ui.label(format!("Source start  {}", data.source_start.get()));
            ui.label(format!("Duration  {} frames", data.range.duration().get()));

            let mut enabled = data.enabled;
            if ui.checkbox(&mut enabled, "Enabled").changed() {
                self.apply(Command::SetClipEnabled {
                    track_id: data.track_id,
                    clip_id: data.clip_id,
                    enabled,
                });
            }

            ui.horizontal(|ui| {
                if ui.button("Split at playhead").clicked() {
                    self.apply(Command::SplitClip {
                        track_id: data.track_id,
                        clip_id: data.clip_id,
                        at: self.playhead,
                    });
                }
                if ui.button("Move to playhead").clicked() {
                    self.apply(Command::MoveClip {
                        track_id: data.track_id,
                        clip_id: data.clip_id,
                        new_start: self.playhead,
                    });
                }
            });
            if let Some(candidate) = self.transition_candidate(&data)
                && ui
                    .button(format!(
                        "Add {} ({} frames)",
                        candidate.kind.label().to_lowercase(),
                        candidate.duration.get()
                    ))
                    .on_hover_text(format!(
                        "{} between the outgoing and incoming clips. Maximum {} frames.",
                        candidate.kind.label(),
                        candidate.max_duration.get()
                    ))
                    .clicked()
            {
                self.apply(Command::AddTransition {
                    track_id: data.track_id,
                    left_clip_id: data.clip_id,
                    right_clip_id: candidate.right_clip_id,
                    duration: candidate.duration,
                    kind: candidate.kind,
                });
            }
            ui.horizontal(|ui| {
                if ui.button("Duplicate").clicked() {
                    self.duplicate_selected();
                }
                if ui.button("Ripple delete").clicked() {
                    self.ripple_delete_selected();
                }
                if ui.button("Delete clip").clicked() {
                    self.apply(Command::RemoveClip {
                        track_id: data.track_id,
                        clip_id: data.clip_id,
                    });
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Slip source").color(TEXT_DIM));
                let one_second =
                    Frame::from_seconds(1.0, self.editor.project().settings().frame_rate()).get();
                let delta = i64::try_from(one_second).unwrap_or(i64::MAX);
                if ui.button("-1s").clicked() {
                    self.slip_selected(-delta);
                }
                if ui.button("+1s").clicked() {
                    self.slip_selected(delta);
                }
            });

            ui.separator();
            ui.heading("Effects");
            let definitions = self.registry.iter().cloned().collect::<Vec<_>>();
            if data.effects.is_empty() {
                ui.label(RichText::new("No effects on this clip.").color(TEXT_DIM));
            }
            let source_frame = (self.playhead >= data.range.start()
                && self.playhead < data.range.end())
            .then(|| {
                data.source_start
                    .saturating_add(self.playhead.saturating_sub(data.range.start()))
            });
            for effect in &data.effects {
                let effect_id = effect.id();
                let name = definitions
                    .iter()
                    .find(|definition| definition.id == *effect.effect_type())
                    .map_or_else(
                        || effect.effect_type().to_string(),
                        |definition| definition.name.clone(),
                    );
                ui.horizontal(|ui| {
                    let mut effect_enabled = effect.enabled();
                    if ui.checkbox(&mut effect_enabled, "").changed() {
                        self.apply(Command::SetEffectEnabled {
                            track_id: data.track_id,
                            clip_id: data.clip_id,
                            effect_id,
                            enabled: effect_enabled,
                        });
                    }
                    ui.label(RichText::new(name).strong());
                    if ui.small_button("Remove").clicked() {
                        self.apply(Command::RemoveEffect {
                            track_id: data.track_id,
                            clip_id: data.clip_id,
                            effect_id,
                        });
                    }
                });
                let definition = definitions
                    .iter()
                    .find(|definition| definition.id == *effect.effect_type());
                for (key, value) in effect.parameters() {
                    if let ParameterValue::Float(current) = value {
                        let (label, min, max) = definition
                            .and_then(|definition| definition.parameter(key))
                            .map_or_else(
                                || (key.clone(), -1.0, 1.0),
                                |parameter| match &parameter.kind {
                                    ParameterKind::Float { min, max, .. } => {
                                        (parameter.label.clone(), *min, *max)
                                    },
                                    _ => (parameter.label.clone(), -1.0, 1.0),
                                },
                            );
                        let keyframes = effect.keyframes_for(key);
                        let active = source_frame.and_then(|frame| effect.keyframe_at(key, frame));
                        let evaluated = source_frame.and_then(|frame| effect.value_at(key, frame));
                        let mut current = match evaluated {
                            Some(ParameterValue::Float(value)) => value,
                            _ => *current,
                        };
                        ui.horizontal(|ui| {
                            if ui
                                .add(egui::Slider::new(&mut current, min..=max).text(label))
                                .changed()
                            {
                                if let Some(frame) = source_frame
                                    && (!keyframes.is_empty() || active.is_some())
                                {
                                    self.apply(Command::SetEffectKeyframe {
                                        track_id: data.track_id,
                                        clip_id: data.clip_id,
                                        effect_id,
                                        parameter: key.clone(),
                                        frame,
                                        value: ParameterValue::Float(current),
                                        interpolation: active
                                            .map_or(KeyframeInterpolation::Linear, |keyframe| {
                                                keyframe.interpolation()
                                            }),
                                    });
                                } else {
                                    self.apply(Command::SetEffectParameter {
                                        track_id: data.track_id,
                                        clip_id: data.clip_id,
                                        effect_id,
                                        key: key.clone(),
                                        value: ParameterValue::Float(current),
                                    });
                                }
                            }
                            if !keyframes.is_empty() {
                                ui.label(
                                    RichText::new(format!("◆ {}", keyframes.len()))
                                        .small()
                                        .color(ACCENT),
                                );
                            }
                            if let Some(frame) = source_frame {
                                if active.is_some() {
                                    if ui.small_button("Remove key").clicked() {
                                        self.apply(Command::RemoveEffectKeyframe {
                                            track_id: data.track_id,
                                            clip_id: data.clip_id,
                                            effect_id,
                                            parameter: key.clone(),
                                            frame,
                                        });
                                    }
                                } else if ui.small_button("Key").clicked() {
                                    self.apply(Command::SetEffectKeyframe {
                                        track_id: data.track_id,
                                        clip_id: data.clip_id,
                                        effect_id,
                                        parameter: key.clone(),
                                        frame,
                                        value: ParameterValue::Float(current),
                                        interpolation: KeyframeInterpolation::Linear,
                                    });
                                }
                                if let Some(keyframe) = active {
                                    let mut interpolation = keyframe.interpolation();
                                    egui::ComboBox::from_id_salt((effect_id, key.as_str()))
                                        .selected_text(match interpolation {
                                            KeyframeInterpolation::Linear => "Linear",
                                            KeyframeInterpolation::Hold => "Hold",
                                            KeyframeInterpolation::Ease => "Ease",
                                        })
                                        .width(72.0)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut interpolation,
                                                KeyframeInterpolation::Linear,
                                                "Linear",
                                            );
                                            ui.selectable_value(
                                                &mut interpolation,
                                                KeyframeInterpolation::Hold,
                                                "Hold",
                                            );
                                            ui.selectable_value(
                                                &mut interpolation,
                                                KeyframeInterpolation::Ease,
                                                "Ease",
                                            );
                                        });
                                    if interpolation != keyframe.interpolation() {
                                        self.apply(Command::SetEffectKeyframe {
                                            track_id: data.track_id,
                                            clip_id: data.clip_id,
                                            effect_id,
                                            parameter: key.clone(),
                                            frame,
                                            value: ParameterValue::Float(current),
                                            interpolation,
                                        });
                                    }
                                }
                            }
                        });
                    } else {
                        ui.label(RichText::new(format!("{key}: {value:?}")).small());
                    }
                }
            }

            ui.separator();
            ui.label(RichText::new("Add effect").color(TEXT_DIM));
            for definition in &definitions {
                if ui.button(format!("+ {}", definition.name)).clicked() {
                    self.apply(Command::AddEffect {
                        track_id: data.track_id,
                        clip_id: data.clip_id,
                        effect: EffectInstance::from_definition(definition),
                    });
                }
            }
        } else {
            let project = self.editor.project();
            let settings = project.settings();
            let project_name = project.name().to_owned();
            let duration = project.timeline().duration();
            let work_range = project.timeline().work_range();
            let media_len = project.media().len();
            ui.label(RichText::new("No clip selected.").color(TEXT_DIM));
            ui.label("Click a clip in the timeline to inspect and edit it.");
            ui.separator();
            ui.heading("Project settings");
            ui.label(format!("Name  {project_name}"));
            let mut width = settings.resolution().width();
            let mut height = settings.resolution().height();
            let mut numerator = settings.frame_rate().numerator();
            let mut denominator = settings.frame_rate().denominator();
            let mut sample_rate = settings.sample_rate().get();
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.label("Resolution");
                changed |= ui
                    .add(egui::DragValue::new(&mut width).range(1..=16384))
                    .changed();
                ui.label("×");
                changed |= ui
                    .add(egui::DragValue::new(&mut height).range(1..=16384))
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label("Frame rate");
                changed |= ui
                    .add(egui::DragValue::new(&mut numerator).range(1..=1000))
                    .changed();
                ui.label("/");
                changed |= ui
                    .add(egui::DragValue::new(&mut denominator).range(1..=1001))
                    .changed();
                ui.label(format!(
                    "{:.3} fps",
                    f64::from(numerator) / f64::from(denominator)
                ));
            });
            ui.horizontal(|ui| {
                ui.label("Sample rate");
                changed |= ui
                    .add(egui::DragValue::new(&mut sample_rate).range(8_000..=192_000))
                    .changed();
                ui.label("Hz");
            });
            if changed {
                match (
                    FrameRate::new(numerator, denominator),
                    Resolution::new(width, height),
                    SampleRate::new(sample_rate),
                ) {
                    (Ok(frame_rate), Ok(resolution), Ok(sample_rate)) => {
                        self.apply(Command::SetProjectSettings {
                            settings: ProjectSettings::new(frame_rate, resolution, sample_rate),
                        });
                    },
                    _ => {
                        self.error = Some("Invalid project settings. Check the values.".to_owned());
                    },
                }
            }
            ui.label(format!("Duration  {}", self.timecode(duration)));
            if let Some(range) = work_range {
                ui.label(format!(
                    "Work range  {} → {}",
                    self.timecode(range.start()),
                    self.timecode(range.end())
                ));
            } else {
                ui.label("Work range  not set");
            }
            ui.label(format!("Media  {media_len} assets"));
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "MCP tool catalog: {} tools",
                    beacon_ai::tool_catalog().len()
                ))
                .small()
                .color(TEXT_DIM),
            );
        }
    }

    fn preview_panel(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_size();
        if available.x < 32.0 || available.y < 32.0 {
            return;
        }
        let (response, painter) = ui.allocate_painter(available, Sense::hover());
        let rect = response.rect;
        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(12, 13, 16));

        let quality = PreviewQuality::Half;
        let (request, plan, fallback_texture, project_name, frame_rate, output, missing_media) = {
            let project = self.editor.project();
            let settings = project.settings();
            let plan = plan_frame(project, self.playhead);
            let missing_media = plan.video_layers.iter().any(|layer| {
                project
                    .media()
                    .get(layer.asset_id)
                    .is_none_or(|asset| !asset.path().is_file())
            });
            let fallback = plan
                .video_layers
                .last()
                .and_then(|layer| self.thumbnails.get(&layer.asset_id).cloned());
            (
                RenderRequest::preview(project, self.playhead, quality),
                plan,
                fallback,
                project.name().to_owned(),
                settings.frame_rate(),
                quality.resolution(settings.resolution()),
                missing_media,
            )
        };
        if !plan.video_layers.is_empty() && !missing_media {
            let media = self.editor.project().media();
            let paths = plan
                .video_layers
                .iter()
                .filter_map(|layer| {
                    media
                        .get(layer.asset_id)
                        .map(|asset| (layer.asset_id, asset.path().to_path_buf()))
                })
                .collect();
            self.request_composited_frame(ui.ctx(), request, plan.clone(), paths);
        }
        let current_rendered = self
            .rendered_frame
            .as_ref()
            .is_some_and(|(rendered, _)| *rendered == request);
        let failed_current = self
            .failed_render
            .is_some_and(|(generation, failed_request)| {
                generation == self.render_generation && failed_request == request
            });
        let preview_texture = self
            .rendered_frame
            .as_ref()
            .filter(|(rendered, _)| *rendered == request)
            .map(|(_, texture)| texture.clone())
            .or(fallback_texture);
        let rendering = self.renderer.is_some() && !current_rendered;

        let aspect = output.aspect_ratio() as f32;
        let inner = rect.shrink(24.0);
        let size = if inner.width() / inner.height() > aspect {
            vec2(inner.height() * aspect, inner.height())
        } else {
            vec2(inner.width(), inner.width() / aspect)
        };
        let video_rect = Rect::from_center_size(inner.center(), size);
        painter.rect_filled(
            video_rect,
            CornerRadius::same(4),
            Color32::from_rgb(8, 9, 12),
        );
        painter.rect_stroke(
            video_rect,
            CornerRadius::same(4),
            Stroke::new(1.0, GRID),
            StrokeKind::Inside,
        );

        if let Some(texture) = preview_texture.as_ref() {
            painter.image(
                texture.id(),
                video_rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let headline = if plan.video_layers.is_empty() {
                "No video at the playhead".to_owned()
            } else if missing_media {
                "Media is offline".to_owned()
            } else if self.renderer.is_none() || failed_current {
                "Preview unavailable".to_owned()
            } else if rendering {
                "Compositing preview…".to_owned()
            } else {
                format!(
                    "{} video layer(s) · {} audio layer(s)",
                    plan.video_layers.len(),
                    plan.audio_layers.len()
                )
            };
            painter.text(
                video_rect.center(),
                Align2::CENTER_CENTER,
                headline,
                FontId::proportional(20.0),
                Color32::from_rgb(176, 184, 198),
            );
        }
        painter.text(
            video_rect.center() + vec2(0.0, 30.0),
            Align2::CENTER_CENTER,
            format!(
                "{}  ·  {}×{}  ·  {:?}",
                self.timecode(self.playhead),
                output.width(),
                output.height(),
                quality
            ),
            FontId::monospace(13.0),
            TEXT_DIM,
        );
        painter.text(
            video_rect.left_top() + vec2(10.0, 8.0),
            Align2::LEFT_TOP,
            format!("{}  ·  {}", project_name, frame_rate.fps()),
            FontId::proportional(12.0),
            TEXT_DIM,
        );
        if !plan.video_layers.is_empty()
            && let Some(histogram) = &self.histogram
        {
            paint_histogram(
                &painter,
                Rect::from_min_size(
                    video_rect.right_top() + vec2(-194.0, 10.0),
                    vec2(184.0, 82.0),
                ),
                histogram,
            );
        }
        paint_audio_meter(
            &painter,
            Rect::from_min_size(
                video_rect.left_bottom() + vec2(10.0, -58.0),
                vec2(184.0, 48.0),
            ),
            self.audio_levels,
        );
    }

    fn timeline_panel(&mut self, ui: &mut egui::Ui) {
        let viewport_width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            let selection_count = self.selection_count();
            let has_selection = selection_count > 0;
            let single_selection = self.single_selection();
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(if selection_count > 1 {
                        "Split selected"
                    } else {
                        "Split at playhead"
                    }),
                )
                .clicked()
            {
                self.split_selected();
            }
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(if selection_count > 1 {
                        format!("Delete {selection_count} clips")
                    } else {
                        "Delete clip".to_owned()
                    }),
                )
                .clicked()
            {
                self.delete_selected();
            }
            if ui
                .add_enabled(
                    single_selection.is_some(),
                    egui::Button::new("Ripple delete"),
                )
                .clicked()
            {
                self.ripple_delete_selected();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Duplicate"))
                .clicked()
            {
                self.duplicate_selected();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Copy"))
                .clicked()
            {
                self.copy_selected();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Cut"))
                .clicked()
            {
                self.cut_selected();
            }
            if ui
                .add_enabled(self.clipboard.is_some(), egui::Button::new("Paste"))
                .on_hover_text("Paste at the playhead (Ctrl+V)")
                .clicked()
            {
                self.paste_clip();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Select all"))
                .on_hover_text("Select every clip (Ctrl+A)")
                .clicked()
            {
                self.select_all_clips();
            }
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(if selection_count > 1 {
                        "Move selection to playhead"
                    } else {
                        "Move to playhead"
                    }),
                )
                .clicked()
            {
                self.move_selected_to_playhead();
            }
            let can_roll = self.selection_count() == 1 && self.roll_with_next_target().is_some();
            if ui
                .add_enabled(can_roll, egui::Button::new("Roll with next"))
                .on_hover_text("Move the edit point between this clip and the next (R)")
                .clicked()
            {
                self.roll_with_next();
            }
            let can_slide = self.selection_count() == 1 && self.can_slide_selected();
            if ui
                .add_enabled(can_slide, egui::Button::new("Slide ◀"))
                .on_hover_text("Move the clip one frame earlier between its neighbours")
                .clicked()
            {
                self.slide_selected(-1);
            }
            if ui
                .add_enabled(can_slide, egui::Button::new("Slide ▶"))
                .on_hover_text("Move the clip one frame later between its neighbours")
                .clicked()
            {
                self.slide_selected(1);
            }
            let can_ripple_trim = self.selection_count() == 1 && self.can_ripple_trim_selected();
            if ui
                .add_enabled(
                    can_ripple_trim,
                    egui::Button::new("Ripple trim to playhead"),
                )
                .on_hover_text("Trim the out point and shift later clips (Shift+R)")
                .clicked()
            {
                self.ripple_trim_selected();
            }
            ui.separator();
            if ui.button("Add marker").clicked() {
                self.add_marker_at_playhead();
            }
            let marker_count = self.editor.project().timeline().markers().len();
            if ui
                .add_enabled(marker_count > 0, egui::Button::new("◀ marker"))
                .clicked()
            {
                self.jump_to_previous_marker();
            }
            if ui
                .add_enabled(marker_count > 0, egui::Button::new("marker ▶"))
                .clicked()
            {
                self.jump_to_next_marker();
            }
            if ui
                .button("◀ clip")
                .on_hover_text("Select the previous clip ([)")
                .clicked()
            {
                self.select_adjacent_clip(false);
            }
            if ui
                .button("clip ▶")
                .on_hover_text("Select the next clip (])")
                .clicked()
            {
                self.select_adjacent_clip(true);
            }
            ui.separator();
            if ui
                .button("Mark in")
                .on_hover_text("Set the work-range in point (I)")
                .clicked()
            {
                self.set_in_point();
            }
            if ui
                .button("Mark out")
                .on_hover_text("Set the work-range out point (O)")
                .clicked()
            {
                self.set_out_point();
            }
            let work_range = self.editor.project().timeline().work_range();
            if ui
                .add_enabled(work_range.is_some(), egui::Button::new("Clear range"))
                .clicked()
            {
                self.clear_in_out();
            }
            if ui
                .add_enabled(
                    work_range.is_some(),
                    egui::Button::new("Ripple delete range"),
                )
                .on_hover_text("Delete the in/out range on unlocked tracks (Shift+Delete)")
                .clicked()
            {
                self.ripple_delete_range();
            }
            ui.checkbox(&mut self.snap_enabled, "Snap");
            ui.separator();
            ui.label(RichText::new("Zoom").color(TEXT_DIM));
            ui.add(egui::Slider::new(&mut self.zoom_px_per_second, 20.0..=240.0).show_value(false));
            if ui
                .button("Fit")
                .on_hover_text("Fit the whole timeline into the view")
                .clicked()
            {
                self.zoom_px_per_second = timeline_view::fit_pixels_per_second(
                    viewport_width,
                    self.editor.project().timeline().duration(),
                    self.editor.project().settings().frame_rate(),
                );
            }
            ui.separator();
            ui.label(
                RichText::new(format!("Playhead {}", self.timecode(self.playhead))).monospace(),
            );
            if self.playing {
                ui.label(RichText::new("▶ playing").color(ACCENT));
            }
        });
        ui.separator();

        let action = timeline_view::show(
            ui,
            self.editor.project(),
            self.playhead,
            self.timeline_selection(),
            self.zoom_px_per_second,
            self.drag,
            self.snap_enabled,
        );
        match action {
            Some(TimelineAction::Scrub(frame)) => {
                if self.playing {
                    self.stop_playback();
                }
                self.playhead = frame;
            },
            Some(TimelineAction::Select {
                track_id,
                clip_id,
                frame,
                additive,
            }) => {
                if self.playing {
                    self.stop_playback();
                }
                self.playhead = frame;
                let selection = Selection { track_id, clip_id };
                if additive {
                    self.toggle_selection(selection);
                } else {
                    self.select_only(selection);
                }
            },
            Some(TimelineAction::SelectTransition {
                track_id,
                transition_id,
                frame,
            }) => {
                if self.playing {
                    self.stop_playback();
                }
                self.playhead = frame;
                self.clear_selection();
                self.selected_transition = Some(TransitionSelection {
                    track_id,
                    transition_id,
                });
            },
            Some(TimelineAction::BeginClipDrag(drag)) => {
                if self.playing {
                    self.stop_playback();
                }
                let selection = Selection {
                    track_id: drag.track_id,
                    clip_id: drag.clip_id,
                };
                if self.is_clip_selected(drag.track_id, drag.clip_id) {
                    self.selected = Some(selection);
                } else if drag.additive {
                    self.toggle_selection(selection);
                } else {
                    self.select_only(selection);
                }
                self.selected_transition = None;
                self.drag = Some(drag);
            },
            Some(TimelineAction::MoveClip {
                track_id,
                clip_id,
                new_start,
            }) => {
                if let Some(drag) = self.drag.take()
                    && drag.track_id == track_id
                    && drag.clip_id == clip_id
                    && drag.origin_start != new_start
                {
                    if self.selection_count() > 1 && self.is_clip_selected(track_id, clip_id) {
                        self.move_selection_by(drag.origin_start, new_start);
                    } else {
                        self.apply(Command::MoveClip {
                            track_id,
                            clip_id,
                            new_start,
                        });
                    }
                }
            },
            None => {},
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(error) = &self.error {
                ui.colored_label(Color32::from_rgb(240, 120, 120), error);
            } else {
                ui.label(RichText::new(&self.status).color(TEXT));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "rev {} · {} selected · undo {} · redo {} · {} MCP tools",
                        self.editor.revision(),
                        self.selection_count(),
                        self.editor.undo_depth(),
                        self.editor.redo_depth(),
                        beacon_ai::tool_catalog().len()
                    ))
                    .small()
                    .color(TEXT_DIM),
                );
            });
        });
    }
}

fn paint_histogram(painter: &egui::Painter, rect: Rect, histogram: &RgbaHistogram) {
    painter.rect_filled(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(8, 10, 14, 190),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, GRID),
        StrokeKind::Inside,
    );
    let maximum = histogram.max().max(1) as f32;
    for (bins, color) in [
        (&histogram.red, Color32::from_rgb(255, 96, 96)),
        (&histogram.green, Color32::from_rgb(96, 220, 128)),
        (&histogram.blue, Color32::from_rgb(96, 150, 255)),
    ] {
        let points = bins
            .iter()
            .enumerate()
            .map(|(index, count)| {
                let x = rect.left() + rect.width() * (index as f32 / 255.0);
                let y = rect.bottom() - rect.height() * (*count as f32 / maximum);
                egui::pos2(x, y)
            })
            .collect();
        painter.add(egui::Shape::line(points, Stroke::new(1.0, color)));
    }
}

fn paint_audio_meter(painter: &egui::Painter, rect: Rect, levels: AudioLevels) {
    painter.rect_filled(
        rect,
        CornerRadius::same(4),
        Color32::from_rgba_unmultiplied(8, 10, 14, 190),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, GRID),
        StrokeKind::Inside,
    );
    painter.text(
        rect.left_top() + vec2(8.0, 6.0),
        Align2::LEFT_TOP,
        "AUDIO",
        FontId::monospace(9.0),
        TEXT_DIM,
    );
    for (index, (label, level)) in [("PEAK", levels.peak), ("RMS", levels.rms)]
        .into_iter()
        .enumerate()
    {
        let y = rect.top() + 18.0 + index as f32 * 13.0;
        painter.text(
            egui::pos2(rect.left() + 8.0, y),
            Align2::LEFT_TOP,
            label,
            FontId::monospace(8.0),
            TEXT_DIM,
        );
        let bar = Rect::from_min_size(
            egui::pos2(rect.left() + 42.0, y + 1.0),
            vec2(rect.width() - 52.0, 7.0),
        );
        painter.rect_filled(bar, CornerRadius::same(2), Color32::from_rgb(24, 29, 37));
        let filled = Rect::from_min_size(
            bar.min,
            vec2(bar.width() * level.clamp(0.0, 1.0), bar.height()),
        );
        let color = if level > 0.95 {
            Color32::from_rgb(240, 100, 100)
        } else if level > 0.75 {
            Color32::from_rgb(240, 200, 100)
        } else {
            ACCENT
        };
        painter.rect_filled(filled, CornerRadius::same(2), color);
    }
}

fn paint_waveform(ui: &mut egui::Ui, peaks: &[f32]) {
    let width = ui.available_width().clamp(80.0, 220.0);
    let (response, painter) = ui.allocate_painter(vec2(width, 28.0), Sense::hover());
    let rect = response.rect;
    painter.rect_filled(rect, CornerRadius::same(2), Color32::from_rgb(20, 24, 30));
    if peaks.is_empty() {
        return;
    }
    let step = rect.width() / peaks.len() as f32;
    for (index, peak) in peaks.iter().enumerate() {
        let x = rect.left() + step * (index as f32 + 0.5);
        let height = (peak.clamp(0.0, 1.0) * rect.height() * 0.45).max(0.5);
        painter.line_segment(
            [
                egui::pos2(x, rect.center().y - height),
                egui::pos2(x, rect.center().y + height),
            ],
            Stroke::new(1.0, ACCENT),
        );
    }
}

fn media_paths_for(project: &Project) -> HashMap<AssetId, PathBuf> {
    project
        .media()
        .iter()
        .map(|asset| (asset.id(), asset.path().to_path_buf()))
        .collect()
}

fn export_state_label(state: &beacon_export::ExportState) -> &'static str {
    match state {
        beacon_export::ExportState::Queued => "queued",
        beacon_export::ExportState::Running { .. } => "running",
        beacon_export::ExportState::Completed { .. } => "completed",
        beacon_export::ExportState::Failed { .. } => "failed",
        beacon_export::ExportState::Cancelled => "cancelled",
    }
}

fn export_state_color(state: &beacon_export::ExportState) -> Color32 {
    match state {
        beacon_export::ExportState::Completed { .. } => Color32::from_rgb(96, 220, 128),
        beacon_export::ExportState::Failed { .. } => Color32::from_rgb(255, 96, 96),
        beacon_export::ExportState::Running { .. } => ACCENT,
        _ => TEXT_DIM,
    }
}

impl Drop for BeaconApp {
    fn drop(&mut self) {
        self.stop_playback();
        if let Some(cancel) = &self.export_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl eframe::App for BeaconApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.advance_playback(ui.ctx());
        self.poll_media_events(ui.ctx());
        self.poll_render_events(ui.ctx());
        self.poll_export(ui.ctx());
        if self.worker.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        }

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::left("media_panel")
            .resizable(true)
            .default_size(270.0)
            .min_size(210.0)
            .show(ui, |ui| self.media_panel(ui));
        egui::Panel::right("inspector_panel")
            .resizable(true)
            .default_size(330.0)
            .min_size(250.0)
            .show(ui, |ui| self.inspector_panel(ui));
        egui::Panel::bottom("status_bar")
            .exact_size(26.0)
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::bottom("timeline_panel")
            .resizable(true)
            .default_size(300.0)
            .min_size(180.0)
            .show(ui, |ui| self.timeline_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.preview_panel(ui));
        self.export_queue_window(ui.ctx());
        self.history_window(ui.ctx());
        self.handle_shortcuts(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> BeaconApp {
        BeaconApp::from_editor(Editor::new(demo::demo_project()), None, None, None)
    }

    #[test]
    fn command_dispatch_updates_project_and_status() {
        let mut app = test_app();
        app.apply(Command::RenameProject {
            name: "Test project".to_owned(),
        });
        assert_eq!(app.editor.project().name(), "Test project");
        assert!(app.error.is_none());
        assert!(app.editor.can_undo());
    }

    #[test]
    fn project_settings_can_be_updated() {
        let mut app = test_app();
        app.apply(Command::SetProjectSettings {
            settings: ProjectSettings::new(
                FrameRate::new(24, 1).expect("frame rate"),
                Resolution::new(1280, 720).expect("resolution"),
                SampleRate::new(44_100).expect("sample rate"),
            ),
        });
        let settings = app.editor.project().settings();
        assert_eq!(settings.frame_rate().fps(), 24.0);
        assert_eq!(settings.resolution().width(), 1280);
        assert_eq!(settings.sample_rate().get(), 44_100);
    }

    #[test]
    fn transitions_can_be_created_and_selected() {
        let mut project = Project::new("Transitions", ProjectSettings::default()).expect("project");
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
        let track = project.timeline().tracks()[0].id();
        let mut app = BeaconApp::from_editor(Editor::new(project), None, None, None);
        let left = app
            .apply(Command::AddClip {
                track_id: track,
                asset_id,
                name: "left".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(50),
                source_start: Frame::ZERO,
            })
            .expect("left clip");
        let EntityRef::Clip(left_id) = left.created[0] else {
            panic!("expected left clip");
        };
        app.apply(Command::AddClip {
            track_id: track,
            asset_id,
            name: "right".to_owned(),
            start: Frame::new(50),
            duration: Frame::new(50),
            source_start: Frame::new(20),
        });
        app.select_only(Selection {
            track_id: track,
            clip_id: left_id,
        });
        let data = app.selected_clip_data().expect("selected clip");
        let candidate = app
            .transition_candidate(&data)
            .expect("transition candidate");
        assert_eq!(candidate.kind, TransitionKind::CrossDissolve);
        assert_eq!(candidate.duration, Frame::new(12));
        assert_eq!(candidate.max_duration, Frame::new(20));
        app.apply(Command::AddTransition {
            track_id: track,
            left_clip_id: left_id,
            right_clip_id: candidate.right_clip_id,
            duration: candidate.duration,
            kind: candidate.kind,
        });
        let transition_id = app
            .editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .find(|candidate| candidate.id() == track)
            .and_then(|track| track.transitions().first())
            .expect("transition")
            .id();
        app.clear_selection();
        app.selected_transition = Some(TransitionSelection {
            track_id: track,
            transition_id,
        });
        let data = app.selected_transition_data().expect("transition data");
        assert_eq!(data.duration, Frame::new(12));
        assert_eq!(data.left_name, "left");
        assert_eq!(data.right_name, "right");
        app.apply(Command::SetTransitionDuration {
            track_id: track,
            transition_id,
            duration: Frame::new(8),
        });
        assert_eq!(
            app.selected_transition_data()
                .expect("transition data")
                .duration,
            Frame::new(8)
        );
    }

    #[test]
    fn audio_clips_offer_audio_crossfade() {
        let mut project =
            Project::new("Audio transitions", ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "asset.wav",
            "media/asset.wav",
            MediaKind::Audio,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        let track = project
            .timeline_mut()
            .add_track("Audio 1", TrackKind::Audio)
            .expect("track");
        let mut app = BeaconApp::from_editor(Editor::new(project), None, None, None);
        let left = app
            .apply(Command::AddClip {
                track_id: track,
                asset_id,
                name: "left".to_owned(),
                start: Frame::ZERO,
                duration: Frame::new(50),
                source_start: Frame::ZERO,
            })
            .expect("left clip");
        let EntityRef::Clip(left_id) = left.created[0] else {
            panic!("expected left clip");
        };
        app.apply(Command::AddClip {
            track_id: track,
            asset_id,
            name: "right".to_owned(),
            start: Frame::new(50),
            duration: Frame::new(50),
            source_start: Frame::new(20),
        });
        app.select_only(Selection {
            track_id: track,
            clip_id: left_id,
        });
        let data = app.selected_clip_data().expect("selected clip");
        let candidate = app
            .transition_candidate(&data)
            .expect("audio transition candidate");
        assert_eq!(candidate.kind, TransitionKind::AudioCrossfade);
        assert_eq!(candidate.duration, Frame::new(12));
    }

    #[test]
    fn unused_assets_can_be_removed_from_the_library() {
        let mut app = test_app();
        let asset = MediaAsset::new(
            AssetId::new(),
            "unused.wav",
            "media/unused.wav",
            MediaKind::Audio,
        )
        .expect("asset");
        let asset_id = asset.id();
        app.apply(Command::AddMediaAsset { asset });
        assert!(!app.asset_in_use(asset_id));
        assert!(app.apply(Command::RemoveMediaAsset { asset_id }).is_some());
        assert!(app.editor.project().media().get(asset_id).is_none());
    }

    #[test]
    fn clip_rename_updates_the_inspector_name() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].id();
        let clip_id = app.editor.project().timeline().tracks()[0].clips()[0].id();
        app.select_only(Selection {
            track_id: track,
            clip_id,
        });
        app.apply(Command::RenameClip {
            track_id: track,
            clip_id,
            name: "Renamed".to_owned(),
        });
        assert_eq!(
            app.selected_clip_data().expect("clip").name,
            "Renamed".to_owned()
        );
    }

    #[test]
    fn markers_can_be_added_navigated_and_removed() {
        let mut app = test_app();
        app.playhead = Frame::new(40);
        app.add_marker_at_playhead();
        let marker_id = app.editor.project().timeline().markers()[0].id();
        assert_eq!(
            app.editor.project().timeline().markers()[0].frame(),
            Frame::new(40)
        );

        app.playhead = Frame::ZERO;
        app.jump_to_next_marker();
        assert_eq!(app.playhead, Frame::new(40));
        app.playhead = Frame::new(100);
        app.jump_to_previous_marker();
        assert_eq!(app.playhead, Frame::new(40));

        app.remove_marker(marker_id);
        assert!(app.editor.project().timeline().markers().is_empty());
    }

    #[test]
    fn in_out_and_ripple_range_commands_update_timeline() {
        let mut app = test_app();
        app.playhead = Frame::new(10);
        app.set_in_point();
        app.playhead = Frame::new(20);
        app.set_out_point();
        assert_eq!(
            app.editor.project().timeline().work_range(),
            Some(TimeRange::new(Frame::new(10), Frame::new(10)))
        );
        assert!(app.editor.can_undo());

        app.clear_in_out();
        assert!(app.editor.project().timeline().work_range().is_none());

        app.ripple_delete_range();
        assert!(app.status.contains("Set both in and out points"));
    }

    #[test]
    fn roll_and_ripple_trim_controls_follow_the_selection() {
        let mut app = test_app();
        let asset_id = app
            .editor
            .project()
            .media()
            .iter()
            .next()
            .expect("asset")
            .id();
        app.apply(Command::AddTrack {
            name: "Edit track".to_owned(),
            kind: TrackKind::Video,
        });
        let track_id = app
            .editor
            .project()
            .timeline()
            .tracks()
            .last()
            .expect("track")
            .id();
        app.apply(Command::AddClip {
            track_id,
            asset_id,
            name: "left".to_owned(),
            start: Frame::ZERO,
            duration: Frame::new(50),
            source_start: Frame::ZERO,
        });
        let left = app
            .editor
            .project()
            .timeline()
            .tracks()
            .last()
            .expect("track")
            .clips()[0]
            .id();
        app.apply(Command::AddClip {
            track_id,
            asset_id,
            name: "right".to_owned(),
            start: Frame::new(50),
            duration: Frame::new(50),
            source_start: Frame::new(50),
        });
        let right = app
            .editor
            .project()
            .timeline()
            .tracks()
            .last()
            .expect("track")
            .clips()[1]
            .id();
        app.apply(Command::AddClip {
            track_id,
            asset_id,
            name: "tail".to_owned(),
            start: Frame::new(100),
            duration: Frame::new(50),
            source_start: Frame::new(100),
        });
        let tail = app
            .editor
            .project()
            .timeline()
            .tracks()
            .last()
            .expect("track")
            .clips()[2]
            .id();

        app.select_only(Selection {
            track_id,
            clip_id: left,
        });
        app.playhead = Frame::new(60);
        assert!(app.roll_with_next_target().is_some());
        app.roll_with_next();
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track_id, right)
                .expect("right")
                .range(),
            TimeRange::new(Frame::new(60), Frame::new(40))
        );

        app.playhead = Frame::new(40);
        assert!(app.can_ripple_trim_selected());
        app.ripple_trim_selected();
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track_id, right)
                .expect("right")
                .range(),
            TimeRange::new(Frame::new(40), Frame::new(40))
        );

        app.select_only(Selection {
            track_id,
            clip_id: right,
        });
        assert!(app.can_slide_selected());
        app.slide_selected(1);
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track_id, right)
                .expect("right")
                .range(),
            TimeRange::new(Frame::new(41), Frame::new(40))
        );
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track_id, tail)
                .expect("tail")
                .range(),
            TimeRange::new(Frame::new(81), Frame::new(49))
        );
    }

    #[test]
    fn adjacent_clip_selection_moves_through_the_timeline() {
        let mut app = test_app();
        app.select_adjacent_clip(true);
        let first = app.selected.expect("first clip");
        app.select_adjacent_clip(true);
        let second = app.selected.expect("second clip");
        assert_ne!(first.clip_id, second.clip_id);
        app.select_adjacent_clip(false);
        assert_eq!(app.selected, Some(first));
    }

    #[test]
    fn copy_and_paste_preserve_effects() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].id();
        let clip = app.editor.project().timeline().tracks()[0].clips()[0].clone();
        let clip_id = clip.id();
        app.select_only(Selection {
            track_id: track,
            clip_id,
        });
        assert!(app.copy_selected());
        app.playhead = Frame::new(330);
        app.paste_clip();
        assert!(app.error.is_none());
        let pasted = app.selected_clip_data().expect("pasted selection");
        assert_ne!(pasted.clip_id, clip_id);
        assert_eq!(pasted.effects.len(), 1);
        assert_eq!(pasted.range.start(), Frame::new(330));
    }

    #[test]
    fn effect_keyframes_are_available_to_the_inspector() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].id();
        let clip = app.editor.project().timeline().tracks()[0].clips()[0].clone();
        let clip_id = clip.id();
        let effect_id = clip.effects()[0].id();
        app.select_only(Selection {
            track_id: track,
            clip_id,
        });
        app.apply(Command::SetEffectKeyframe {
            track_id: track,
            clip_id,
            effect_id,
            parameter: "amount".to_owned(),
            frame: Frame::new(10),
            value: ParameterValue::Float(0.5),
            interpolation: KeyframeInterpolation::Ease,
        });
        assert!(app.error.is_none());
        let data = app.selected_clip_data().expect("selection");
        let effect = data
            .effects
            .iter()
            .find(|effect| effect.id() == effect_id)
            .expect("effect");
        let keyframe = effect
            .keyframe_at("amount", Frame::new(10))
            .expect("keyframe");
        assert_eq!(keyframe.value(), &ParameterValue::Float(0.5));
        assert_eq!(keyframe.interpolation(), KeyframeInterpolation::Ease);
    }

    #[test]
    fn playback_respects_the_work_range_and_looping() {
        let mut app = test_app();
        app.apply(Command::SetInPoint {
            frame: Frame::new(20),
        });
        app.apply(Command::SetOutPoint {
            frame: Frame::new(50),
        });
        assert_eq!(app.playback_bounds(), (Frame::new(20), Frame::new(50)));

        app.looping = true;
        assert_eq!(app.wrap_playback(Frame::new(50)), (Frame::new(20), true));
        app.looping = false;
        assert_eq!(app.wrap_playback(Frame::new(50)), (Frame::new(50), false));

        app.playhead = Frame::new(5);
        app.toggle_playback();
        assert_eq!(app.playhead, Frame::new(20));
        assert!(app.playing);
    }

    #[test]
    fn failed_command_sets_error_without_mutating_project() {
        let mut app = test_app();
        let before = app.editor.project().timeline().duration();
        let track = app.editor.project().timeline().tracks()[0].id();
        app.apply(Command::AddClip {
            track_id: track,
            asset_id: AssetId::new(),
            name: "missing".to_owned(),
            start: Frame::ZERO,
            duration: Frame::new(10),
            source_start: Frame::ZERO,
        });
        assert!(app.error.is_some());
        assert_eq!(app.editor.project().timeline().duration(), before);
    }

    #[test]
    fn adding_an_asset_uses_a_compatible_video_track() {
        let mut app = test_app();
        let asset = MediaAsset::new(
            AssetId::new(),
            "imported.mp4",
            "media/imported.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(120));
        app.apply(Command::AddMediaAsset {
            asset: asset.clone(),
        });
        app.add_asset_to_timeline(&asset);

        let track = app
            .editor
            .project()
            .timeline()
            .tracks()
            .iter()
            .find(|track| track.kind() == TrackKind::Video)
            .expect("video track");
        let clip = track.clips().last().expect("added clip");
        assert_eq!(clip.asset_id(), asset.id());
        assert_eq!(clip.range().duration(), Frame::new(120));
    }

    #[test]
    fn selection_is_cleared_when_the_clip_is_removed() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].clone();
        let clip = track.clips()[0].clone();
        app.select_only(Selection {
            track_id: track.id(),
            clip_id: clip.id(),
        });
        app.apply(Command::RemoveClip {
            track_id: track.id(),
            clip_id: clip.id(),
        });
        assert!(app.selected.is_none());
    }

    #[test]
    fn duplicate_and_ripple_delete_operate_on_the_selection() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].clone();
        let clip = track.clips()[0].clone();
        app.select_only(Selection {
            track_id: track.id(),
            clip_id: clip.id(),
        });
        let before = track.clips().len();
        app.duplicate_selected();
        assert!(app.error.is_none());
        let after = app
            .editor
            .project()
            .timeline()
            .track(track.id())
            .expect("track")
            .clips()
            .len();
        assert_eq!(after, before + 1);

        app.select_only(Selection {
            track_id: track.id(),
            clip_id: clip.id(),
        });
        app.ripple_delete_selected();
        assert!(app.error.is_none());
        assert!(
            app.editor
                .project()
                .timeline()
                .find_clip(clip.id())
                .is_none()
        );
        assert!(app.selected.is_none());
    }

    #[test]
    fn multi_selection_toggles_and_selects_all_clips() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].id();
        let first = Selection {
            track_id: track,
            clip_id: app.editor.project().timeline().tracks()[0].clips()[0].id(),
        };
        let second = Selection {
            track_id: track,
            clip_id: app.editor.project().timeline().tracks()[0].clips()[1].id(),
        };
        app.select_only(first);
        app.toggle_selection(second);
        assert_eq!(app.selection_count(), 2);
        assert!(app.is_clip_selected(second.track_id, second.clip_id));
        app.toggle_selection(first);
        assert_eq!(app.selection_count(), 1);
        assert_eq!(app.selected, Some(second));

        app.select_all_clips();
        assert_eq!(app.selection_count(), 4);
        app.clear_selection();
        assert_eq!(app.selection_count(), 0);
        assert!(app.selected.is_none());
    }

    #[test]
    fn multi_selection_delete_is_one_undo_step() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].clone();
        let first = track.clips()[0].clone();
        let second = track.clips()[1].clone();
        app.select_only(Selection {
            track_id: track.id(),
            clip_id: first.id(),
        });
        app.toggle_selection(Selection {
            track_id: track.id(),
            clip_id: second.id(),
        });
        let undo_before = app.editor.undo_depth();
        app.delete_selected();
        assert!(app.error.is_none());
        assert!(
            app.editor
                .project()
                .timeline()
                .find_clip(first.id())
                .is_none()
        );
        assert!(
            app.editor
                .project()
                .timeline()
                .find_clip(second.id())
                .is_none()
        );
        assert_eq!(app.editor.undo_depth(), undo_before + 1);
        assert!(app.selected.is_none());

        assert!(app.editor.undo());
        assert!(
            app.editor
                .project()
                .timeline()
                .find_clip(first.id())
                .is_some()
        );
        assert!(
            app.editor
                .project()
                .timeline()
                .find_clip(second.id())
                .is_some()
        );
    }

    #[test]
    fn multi_selection_copy_paste_preserves_relative_layout() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].clone();
        let first = track.clips()[0].clone();
        let second = track.clips()[1].clone();
        app.select_only(Selection {
            track_id: track.id(),
            clip_id: first.id(),
        });
        app.toggle_selection(Selection {
            track_id: track.id(),
            clip_id: second.id(),
        });
        assert!(app.copy_selected());
        app.playhead = Frame::new(300);
        app.paste_clip();
        assert!(app.error.is_none());
        let clips = app.editor.project().timeline().tracks()[0].clips();
        assert_eq!(clips.len(), 4);
        assert_eq!(app.selection_count(), 2);
        assert_eq!(app.editor.undo_depth(), 1);
        let pasted = app.selection_list();
        let starts = pasted
            .iter()
            .map(|selection| {
                app.editor
                    .project()
                    .timeline()
                    .clip(selection.track_id, selection.clip_id)
                    .expect("pasted clip")
                    .range()
                    .start()
            })
            .collect::<Vec<_>>();
        assert_eq!(starts, vec![Frame::new(300), Frame::new(450)]);

        assert!(app.editor.undo());
        assert_eq!(app.editor.project().timeline().tracks()[0].clips().len(), 2);
    }

    #[test]
    fn multi_selection_duplicate_and_move_are_grouped() {
        let mut app = test_app();
        let track = app.editor.project().timeline().tracks()[0].clone();
        let first = track.clips()[0].clone();
        let second = track.clips()[1].clone();
        app.select_only(Selection {
            track_id: track.id(),
            clip_id: first.id(),
        });
        app.toggle_selection(Selection {
            track_id: track.id(),
            clip_id: second.id(),
        });
        app.duplicate_selected();
        assert!(app.error.is_none());
        assert_eq!(app.editor.project().timeline().tracks()[0].clips().len(), 4);
        assert_eq!(app.selection_count(), 2);
        assert_eq!(app.editor.undo_depth(), 1);
        assert!(app.editor.undo());

        app.select_only(Selection {
            track_id: track.id(),
            clip_id: first.id(),
        });
        app.toggle_selection(Selection {
            track_id: track.id(),
            clip_id: second.id(),
        });
        app.move_selection_by(Frame::ZERO, Frame::new(100));
        assert!(app.error.is_none());
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track.id(), first.id())
                .expect("first")
                .range()
                .start(),
            Frame::new(100)
        );
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track.id(), second.id())
                .expect("second")
                .range()
                .start(),
            Frame::new(250)
        );
        assert_eq!(app.editor.undo_depth(), 1);
        assert!(app.editor.undo());
        assert_eq!(
            app.editor
                .project()
                .timeline()
                .clip(track.id(), first.id())
                .expect("first")
                .range()
                .start(),
            Frame::ZERO
        );
    }

    #[test]
    fn export_queue_marks_jobs_failed_without_a_backend() {
        let mut app = test_app();
        let settings = ExportPreset::h264_source(app.editor.project())
            .expect("preset")
            .settings;
        let job_id = app
            .export_queue
            .enqueue("queued-export.mp4", settings)
            .expect("enqueue");
        app.export_projects
            .insert(job_id, app.editor.project().clone());
        app.start_next_export();
        assert!(app.export_queue.active_id().is_none());
        assert!(matches!(
            app.export_queue.job(job_id).expect("job").state(),
            beacon_export::ExportState::Failed { .. }
        ));
    }
}
