//! Main application shell and panels.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use beacon_command::{Command, CommandResult, Editor, EntityRef};
use beacon_core::{
    AssetId, ClipId, Frame, FrameRate, MarkerId, Resolution, SampleRate, TimeRange, TrackId,
};
use beacon_effects::{
    EffectInstance, EffectRegistry, KeyframeInterpolation, ParameterKind, ParameterValue,
};
use beacon_media::{
    FfmpegSidecar, MediaAsset, MediaBackend, MediaError, MediaEvent, MediaJob, MediaKind,
    MediaWorker, PreviewFrameRequest, Thumbnail, WaveformPeaks,
};
use beacon_project::{Project, ProjectSettings};
use beacon_render::{PreviewQuality, plan_frame};
use beacon_timeline::{Clip, MarkerColor, TrackKind};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, vec2,
};

use crate::demo;
use crate::theme::{self, ACCENT, GRID, TEXT, TEXT_DIM};
use crate::timeline_view::{self, ClipDrag, TimelineAction};

const PREVIEW_CACHE_CAPACITY: usize = 24;
const PREVIEW_MAX_WIDTH: u32 = 960;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    track_id: TrackId,
    clip_id: ClipId,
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

/// The Beacon desktop application.
pub(crate) struct BeaconApp {
    editor: Editor,
    registry: EffectRegistry,
    project_path: Option<PathBuf>,
    worker: Option<MediaWorker>,
    pending_imports: HashMap<AssetId, PendingImport>,
    thumbnails: HashMap<AssetId, egui::TextureHandle>,
    waveforms: HashMap<AssetId, WaveformPeaks>,
    preview_frames: HashMap<PreviewFrameRequest, egui::TextureHandle>,
    preview_order: VecDeque<PreviewFrameRequest>,
    pending_preview: Option<PreviewFrameRequest>,
    playhead: Frame,
    playing: bool,
    looping: bool,
    play_accumulator: f64,
    selected: Option<Selection>,
    clip_name_edit: Option<(ClipId, String)>,
    marker_name_edit: Option<(MarkerId, String)>,
    clipboard: Option<Clip>,
    drag: Option<ClipDrag>,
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
        let (worker, backend_error) = match FfmpegSidecar::discover() {
            Ok(backend) => {
                let backend: Arc<dyn MediaBackend> = Arc::new(backend);
                (Some(MediaWorker::new(backend, 2, 32)), None)
            },
            Err(error) => (
                None,
                Some(format!(
                    "Media backend unavailable: {error}. Install FFmpeg and restart Beacon."
                )),
            ),
        };
        Self::from_editor(Editor::new(demo::demo_project()), worker, backend_error)
    }

    fn from_editor(
        editor: Editor,
        worker: Option<MediaWorker>,
        startup_error: Option<String>,
    ) -> Self {
        Self {
            editor,
            registry: EffectRegistry::with_builtins(),
            project_path: None,
            worker,
            pending_imports: HashMap::new(),
            thumbnails: HashMap::new(),
            waveforms: HashMap::new(),
            preview_frames: HashMap::new(),
            preview_order: VecDeque::new(),
            pending_preview: None,
            playhead: Frame::ZERO,
            playing: false,
            looping: false,
            play_accumulator: 0.0,
            selected: None,
            clip_name_edit: None,
            marker_name_edit: None,
            clipboard: None,
            drag: None,
            snap_enabled: true,
            status: "Ready. Select a clip or press Play.".to_owned(),
            error: startup_error,
            new_track_name: "Track".to_owned(),
            new_track_kind: TrackKind::Video,
            zoom_px_per_second: 80.0,
        }
    }

    fn apply(&mut self, command: Command) -> Option<CommandResult> {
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

    fn validate_selection(&mut self) {
        if let Some(selection) = self.selected {
            let still_exists = self
                .editor
                .project()
                .timeline()
                .find_clip(selection.clip_id)
                .is_some_and(|(track, _)| track.id() == selection.track_id);
            if !still_exists {
                self.selected = None;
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
        let Some(selection) = self.selected else {
            return;
        };
        let new_start = self
            .editor
            .project()
            .timeline()
            .track(selection.track_id)
            .map(beacon_timeline::Track::duration);
        if let Some(new_start) = new_start {
            self.apply(Command::DuplicateClip {
                track_id: selection.track_id,
                clip_id: selection.clip_id,
                new_start,
            });
        }
    }

    fn copy_selected(&mut self) -> bool {
        let Some(selection) = self.selected else {
            self.error = Some("Select a clip to copy.".to_owned());
            return false;
        };
        let Some((track, clip)) = self
            .editor
            .project()
            .timeline()
            .find_clip(selection.clip_id)
        else {
            self.error = Some("Selected clip no longer exists.".to_owned());
            return false;
        };
        if track.id() != selection.track_id {
            self.error = Some("Selected clip no longer belongs to this track.".to_owned());
            return false;
        }
        self.clipboard = Some(clip.clone());
        self.status = format!("Copied clip {:?}", clip.name());
        self.error = None;
        true
    }

    fn select_adjacent_clip(&mut self, forward: bool) {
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
        self.selected = Some(Selection { track_id, clip_id });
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
        if let Some(selection) = self.selected {
            self.apply(Command::RemoveClip {
                track_id: selection.track_id,
                clip_id: selection.clip_id,
            });
        }
    }

    fn paste_clip(&mut self) {
        let Some(template) = self.clipboard.clone() else {
            self.error = Some("Clipboard is empty. Copy a clip first.".to_owned());
            return;
        };
        let Some(asset) = self.editor.project().media().get(template.asset_id()) else {
            self.error = Some("The copied clip's media asset is missing.".to_owned());
            return;
        };
        let media_kind = asset.kind();
        let accepts = |track_kind: TrackKind| match track_kind {
            TrackKind::Video => media_kind.is_visual(),
            TrackKind::Audio => media_kind == MediaKind::Audio,
            TrackKind::Subtitle => false,
        };
        let selected_track = self
            .selected
            .and_then(|selection| self.editor.project().timeline().track(selection.track_id))
            .filter(|track| accepts(track.kind()))
            .map(|track| track.id());
        let track_id = selected_track.or_else(|| {
            self.editor
                .project()
                .timeline()
                .tracks()
                .iter()
                .find(|track| accepts(track.kind()))
                .map(|track| track.id())
        });
        let Some(track_id) = track_id else {
            self.error = Some("No compatible track is available for this clip.".to_owned());
            return;
        };
        let new_start = self.playhead;
        if let Some(result) = self.apply(Command::InsertClip {
            track_id,
            clip: template,
            new_start,
        }) && let Some(EntityRef::Clip(clip_id)) = result.created.first()
        {
            self.selected = Some(Selection {
                track_id,
                clip_id: *clip_id,
            });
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
        self.playhead = Frame::ZERO;
        self.playing = false;
        self.play_accumulator = 0.0;
        self.selected = None;
        self.drag = None;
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
        self.preview_frames
            .retain(|request, _| request.asset_id != asset_id);
        self.preview_order
            .retain(|request| request.asset_id != asset_id);
        if self
            .pending_preview
            .is_some_and(|request| request.asset_id == asset_id)
        {
            self.pending_preview = None;
        }
    }

    fn clear_media_cache(&mut self) {
        self.pending_imports.clear();
        self.thumbnails.clear();
        self.waveforms.clear();
        self.preview_frames.clear();
        self.preview_order.clear();
        self.pending_preview = None;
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
            MediaEvent::PreviewFrameReady { request, result } => {
                if self.pending_preview == Some(request) {
                    self.pending_preview = None;
                }
                if self
                    .editor
                    .project()
                    .media()
                    .get(request.asset_id)
                    .is_none()
                {
                    return;
                }
                match result {
                    Ok(thumbnail) => self.store_preview_frame(ctx, request, thumbnail),
                    Err(error) => self.error = Some(format!("Preview frame failed: {error}")),
                }
                ctx.request_repaint();
            },
            MediaEvent::WaveformReady { asset_id, result } => match result {
                Ok(waveform) => {
                    self.waveforms.insert(asset_id, waveform);
                },
                Err(error) => self.error = Some(format!("Waveform failed: {error}")),
            },
        }
    }

    fn store_preview_frame(
        &mut self,
        ctx: &egui::Context,
        request: PreviewFrameRequest,
        thumbnail: Thumbnail,
    ) {
        let resolution = thumbnail.resolution();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [resolution.width() as usize, resolution.height() as usize],
            thumbnail.rgba(),
        );
        let texture = ctx.load_texture(
            format!(
                "beacon-preview-{}-{}-{}",
                request.asset_id,
                request.source_frame.get(),
                request.max_width
            ),
            image,
            egui::TextureOptions::LINEAR,
        );
        if self.preview_frames.insert(request, texture).is_none() {
            self.preview_order.push_back(request);
        }
        while self.preview_order.len() > PREVIEW_CACHE_CAPACITY {
            if let Some(evicted) = self.preview_order.pop_front() {
                self.preview_frames.remove(&evicted);
            }
        }
    }

    fn request_preview_frame(
        &mut self,
        ctx: &egui::Context,
        request: PreviewFrameRequest,
        path: PathBuf,
        at_seconds: f64,
    ) {
        if self.playing
            || self.pending_preview.is_some()
            || self.preview_frames.contains_key(&request)
        {
            return;
        }
        let Some(worker) = &self.worker else {
            return;
        };
        match worker.submit(MediaJob::PreviewFrame {
            request,
            path,
            at_seconds,
        }) {
            Ok(()) => {
                self.pending_preview = Some(request);
                ctx.request_repaint();
            },
            Err(MediaError::WorkerBusy) => {},
            Err(error) => self.error = Some(format!("Preview frame failed: {error}")),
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
        let (start, end) = self.playback_bounds();
        if !self.playing && (self.playhead < start || self.playhead >= end) {
            self.playhead = start;
        }
        self.playing = !self.playing;
    }

    fn advance_playback(&mut self, ctx: &egui::Context) {
        if !self.playing {
            return;
        }
        let frame_rate = self.editor.project().settings().frame_rate();
        let delta = f64::from(ctx.input(|input| input.stable_dt).min(0.1));
        self.play_accumulator += delta * frame_rate.fps();
        let advance = self.play_accumulator.floor();
        if advance >= 1.0 {
            self.play_accumulator -= advance;
            let next = self.playhead.saturating_add(Frame::new(advance as u64));
            let (playhead, playing) = self.wrap_playback(next);
            self.playhead = playhead;
            self.playing = playing;
            if !playing {
                self.play_accumulator = 0.0;
            }
        }
        ctx.request_repaint();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.drag = None;
        }
        if ctx.egui_wants_keyboard_input() || self.drag.is_some() {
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
                input.modifiers,
            )
        });

        if undo {
            self.editor.undo();
            self.drag = None;
            self.validate_selection();
        }
        if redo {
            self.editor.redo();
            self.drag = None;
            self.validate_selection();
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
            self.playhead = Frame::ZERO;
        }
        if left || right {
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
        if split && let Some(selection) = self.selected {
            self.apply(Command::SplitClip {
                track_id: selection.track_id,
                clip_id: selection.clip_id,
                at: self.playhead,
            });
        }
        if duplicate {
            self.duplicate_selected();
        }
        if (delete || backspace)
            && let Some(selection) = self.selected
        {
            self.apply(Command::RemoveClip {
                track_id: selection.track_id,
                clip_id: selection.clip_id,
            });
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
            ui.separator();
            let can_undo = self.editor.can_undo();
            let can_redo = self.editor.can_redo();
            if ui
                .add_enabled(can_undo, egui::Button::new("Undo"))
                .clicked()
            {
                self.editor.undo();
                self.validate_selection();
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("Redo"))
                .clicked()
            {
                self.editor.redo();
                self.validate_selection();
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

        let project = self.editor.project();
        let settings = project.settings();
        let project_name = project.name().to_owned();
        let plan = plan_frame(project, self.playhead);
        let quality = PreviewQuality::Half;
        let output = quality.resolution(settings.resolution());
        let preview_request = plan.video_layers.last().and_then(|layer| {
            let asset = project.media().get(layer.asset_id)?;
            Some((
                PreviewFrameRequest {
                    asset_id: layer.asset_id,
                    source_frame: layer.source_frame,
                    max_width: output.width().min(PREVIEW_MAX_WIDTH),
                },
                asset.path().to_path_buf(),
                layer.source_frame.as_seconds(settings.frame_rate()),
            ))
        });
        let preview_texture = preview_request
            .as_ref()
            .and_then(|(request, _, _)| self.preview_frames.get(request).cloned());
        let fallback_texture = plan
            .video_layers
            .last()
            .and_then(|layer| self.thumbnails.get(&layer.asset_id).cloned());
        let decoding = preview_request
            .as_ref()
            .is_some_and(|(request, _, _)| self.pending_preview == Some(*request));

        let aspect = settings.resolution().aspect_ratio() as f32;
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

        if let Some(texture) = preview_texture.as_ref().or(fallback_texture.as_ref()) {
            painter.image(
                texture.id(),
                video_rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let headline = if plan.is_empty() {
                "No media at the playhead".to_owned()
            } else if decoding {
                "Decoding preview frame…".to_owned()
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
            format!("{}  ·  {}", project_name, settings.frame_rate().fps()),
            FontId::proportional(12.0),
            TEXT_DIM,
        );

        if let Some((request, path, at_seconds)) = preview_request {
            self.request_preview_frame(ui.ctx(), request, path, at_seconds);
        }
    }

    fn timeline_panel(&mut self, ui: &mut egui::Ui) {
        let viewport_width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            let selected = self.selected;
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Split at playhead"))
                .clicked()
                && let Some(selection) = selected
            {
                self.apply(Command::SplitClip {
                    track_id: selection.track_id,
                    clip_id: selection.clip_id,
                    at: self.playhead,
                });
            }
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Delete clip"))
                .clicked()
                && let Some(selection) = selected
            {
                self.apply(Command::RemoveClip {
                    track_id: selection.track_id,
                    clip_id: selection.clip_id,
                });
            }
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Ripple delete"))
                .clicked()
            {
                self.ripple_delete_selected();
            }
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Duplicate"))
                .clicked()
            {
                self.duplicate_selected();
            }
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Copy"))
                .clicked()
            {
                self.copy_selected();
            }
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Cut"))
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
                .add_enabled(selected.is_some(), egui::Button::new("Move to playhead"))
                .clicked()
                && let Some(selection) = selected
            {
                self.apply(Command::MoveClip {
                    track_id: selection.track_id,
                    clip_id: selection.clip_id,
                    new_start: self.playhead,
                });
            }
            let can_roll = self.roll_with_next_target().is_some();
            if ui
                .add_enabled(can_roll, egui::Button::new("Roll with next"))
                .on_hover_text("Move the edit point between this clip and the next (R)")
                .clicked()
            {
                self.roll_with_next();
            }
            let can_ripple_trim = self.can_ripple_trim_selected();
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
            self.selected
                .map(|selection| (selection.track_id, selection.clip_id)),
            self.zoom_px_per_second,
            self.drag,
            self.snap_enabled,
        );
        match action {
            Some(TimelineAction::Scrub(frame)) => self.playhead = frame,
            Some(TimelineAction::Select {
                track_id,
                clip_id,
                frame,
            }) => {
                self.playhead = frame;
                self.selected = Some(Selection { track_id, clip_id });
            },
            Some(TimelineAction::BeginClipDrag(drag)) => {
                self.selected = Some(Selection {
                    track_id: drag.track_id,
                    clip_id: drag.clip_id,
                });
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
                    self.apply(Command::MoveClip {
                        track_id,
                        clip_id,
                        new_start,
                    });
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
                        "rev {} · undo {} · redo {} · {} MCP tools",
                        self.editor.revision(),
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

impl eframe::App for BeaconApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.advance_playback(ui.ctx());
        self.poll_media_events(ui.ctx());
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
        self.handle_shortcuts(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app() -> BeaconApp {
        BeaconApp::from_editor(Editor::new(demo::demo_project()), None, None)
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
        app.selected = Some(Selection {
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

        app.selected = Some(Selection {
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
        app.selected = Some(Selection {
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
        app.selected = Some(Selection {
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
        app.selected = Some(Selection {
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
        app.selected = Some(Selection {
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

        app.selected = Some(Selection {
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
    fn preview_cache_evicts_old_frames() {
        let mut app = test_app();
        let ctx = egui::Context::default();
        let resolution = Resolution::new(1, 1).expect("resolution");
        for index in 0..=PREVIEW_CACHE_CAPACITY {
            let request = PreviewFrameRequest {
                asset_id: AssetId::new(),
                source_frame: Frame::new(index as u64),
                max_width: 1,
            };
            let thumbnail = Thumbnail::new(resolution, vec![0, 0, 0, 255]).expect("thumbnail");
            app.store_preview_frame(&ctx, request, thumbnail);
        }
        assert_eq!(app.preview_frames.len(), PREVIEW_CACHE_CAPACITY);
        assert_eq!(app.preview_order.len(), PREVIEW_CACHE_CAPACITY);
    }
}
