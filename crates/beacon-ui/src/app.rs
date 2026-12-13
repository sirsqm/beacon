//! Main application shell and panels.

use beacon_command::{Command, Editor};
use beacon_core::{ClipId, Frame, TimeRange, TrackId};
use beacon_effects::{EffectInstance, EffectRegistry, ParameterKind, ParameterValue};
use beacon_media::{MediaAsset, MediaKind};
use beacon_project::{Project, ProjectSettings};
use beacon_render::{PreviewQuality, plan_frame};
use beacon_timeline::TrackKind;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, vec2,
};

use crate::demo;
use crate::theme::{self, ACCENT, GRID, TEXT, TEXT_DIM};
use crate::timeline_view::{self, TimelineAction};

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

/// The Beacon desktop application.
pub(crate) struct BeaconApp {
    editor: Editor,
    registry: EffectRegistry,
    project_path: String,
    playhead: Frame,
    playing: bool,
    play_accumulator: f64,
    selected: Option<Selection>,
    status: String,
    error: Option<String>,
    new_track_name: String,
    new_track_kind: TrackKind,
    zoom_px_per_second: f32,
}

impl BeaconApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        Self {
            editor: Editor::new(demo::demo_project()),
            registry: EffectRegistry::with_builtins(),
            project_path: "beacon-project.json".to_owned(),
            playhead: Frame::ZERO,
            playing: false,
            play_accumulator: 0.0,
            selected: None,
            status: "Ready. Select a clip or press Play.".to_owned(),
            error: None,
            new_track_name: "Track".to_owned(),
            new_track_kind: TrackKind::Video,
            zoom_px_per_second: 80.0,
        }
    }

    fn apply(&mut self, command: Command) {
        match self.editor.execute(&command) {
            Ok(result) => {
                self.status = result.summary;
                self.error = None;
            },
            Err(error) => {
                self.error = Some(error.to_string());
            },
        }
        self.validate_selection();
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
    }

    fn new_project(&mut self) {
        match Project::new("Untitled", ProjectSettings::default()) {
            Ok(project) => {
                self.editor.replace_project(project);
                self.reset_view();
                self.status = "Created a new project.".to_owned();
                self.error = None;
            },
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn open_project(&mut self) {
        let path = self.project_path.trim().to_owned();
        if path.is_empty() {
            self.error = Some("Enter a project path first.".to_owned());
            return;
        }
        match Project::load(&path) {
            Ok(project) => {
                self.editor.replace_project(project);
                self.reset_view();
                self.status = format!("Opened {path}");
                self.error = None;
            },
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn save_project(&mut self) {
        let path = self.project_path.trim().to_owned();
        if path.is_empty() {
            self.error = Some("Enter a project path first.".to_owned());
            return;
        }
        match self.editor.project().save(&path) {
            Ok(()) => {
                self.editor.mark_saved();
                self.status = format!("Saved {path}");
                self.error = None;
            },
            Err(error) => self.error = Some(error.to_string()),
        }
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
            let duration = self.editor.project().timeline().duration();
            if next >= duration {
                self.playhead = duration;
                self.playing = false;
            } else {
                self.playhead = next;
            }
        }
        ctx.request_repaint();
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
                if !self.playing && self.playhead >= self.editor.project().timeline().duration() {
                    self.playhead = Frame::ZERO;
                }
                self.playing = !self.playing;
            }
            ui.label(
                RichText::new(self.timecode(self.playhead))
                    .monospace()
                    .size(13.0),
            );
            ui.separator();
            ui.label(RichText::new("Project file").color(TEXT_DIM));
            ui.add(egui::TextEdit::singleline(&mut self.project_path).desired_width(220.0));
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
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(asset.kind().label()).strong().color(ACCENT));
                            ui.label(asset.name());
                        });
                        ui.label(
                            RichText::new(asset.path().display().to_string())
                                .small()
                                .color(TEXT_DIM),
                        );
                        let duration = asset.duration().map_or_else(
                            || "duration unknown".to_owned(),
                            |value| format!("{} frames", value.get()),
                        );
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(duration).small().color(TEXT_DIM));
                            if ui.small_button("Add to timeline").clicked() {
                                self.add_asset_to_timeline(&asset);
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
        for track in self.editor.project().timeline().tracks() {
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
            });
        }
    }

    fn inspector_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Inspector");
        ui.separator();
        if let Some(data) = self.selected_clip_data() {
            ui.label(RichText::new(&data.name).heading());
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
            if ui.button("Delete clip").clicked() {
                self.apply(Command::RemoveClip {
                    track_id: data.track_id,
                    clip_id: data.clip_id,
                });
            }

            ui.separator();
            ui.heading("Effects");
            let definitions = self.registry.iter().cloned().collect::<Vec<_>>();
            if data.effects.is_empty() {
                ui.label(RichText::new("No effects on this clip.").color(TEXT_DIM));
            }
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
                        let mut current = *current;
                        if ui
                            .add(egui::Slider::new(&mut current, min..=max).text(label))
                            .changed()
                        {
                            self.apply(Command::SetEffectParameter {
                                track_id: data.track_id,
                                clip_id: data.clip_id,
                                effect_id,
                                key: key.clone(),
                                value: ParameterValue::Float(current),
                            });
                        }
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
            ui.label(RichText::new("No clip selected.").color(TEXT_DIM));
            ui.label("Click a clip in the timeline to inspect and edit it.");
            ui.separator();
            ui.heading("Project");
            let settings = project.settings();
            ui.label(format!("Name  {}", project.name()));
            ui.label(format!(
                "Resolution  {}×{}",
                settings.resolution().width(),
                settings.resolution().height()
            ));
            ui.label(format!(
                "Frame rate  {:.3} fps",
                settings.frame_rate().fps()
            ));
            ui.label(format!("Audio  {} Hz", settings.sample_rate().get()));
            ui.label(format!(
                "Duration  {}",
                self.timecode(project.timeline().duration())
            ));
            ui.label(format!("Media  {} assets", project.media().len()));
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

        let plan = plan_frame(project, self.playhead);
        let quality = PreviewQuality::Half;
        let headline = if plan.is_empty() {
            "No media at the playhead".to_owned()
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
        painter.text(
            video_rect.center() + vec2(0.0, 30.0),
            Align2::CENTER_CENTER,
            format!(
                "{}  ·  {}×{}  ·  {:?}",
                self.timecode(self.playhead),
                quality.resolution(settings.resolution()).width(),
                quality.resolution(settings.resolution()).height(),
                quality
            ),
            FontId::monospace(13.0),
            TEXT_DIM,
        );
        painter.text(
            video_rect.left_top() + vec2(10.0, 8.0),
            Align2::LEFT_TOP,
            format!("{}  ·  {}", project.name(), settings.frame_rate().fps()),
            FontId::proportional(12.0),
            TEXT_DIM,
        );
    }

    fn timeline_panel(&mut self, ui: &mut egui::Ui) {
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
            ui.separator();
            ui.label(RichText::new("Zoom").color(TEXT_DIM));
            ui.add(egui::Slider::new(&mut self.zoom_px_per_second, 20.0..=240.0).show_value(false));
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

impl eframe::App for BeaconApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.advance_playback(ui.ctx());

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
    }
}
