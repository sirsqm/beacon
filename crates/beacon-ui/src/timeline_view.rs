//! Interactive timeline painting and hit testing.

use beacon_core::{ClipId, Frame, FrameRate, TimeRange, TrackId, TransitionId};
use beacon_project::Project;
use beacon_timeline::{Marker, MarkerColor, Track, TrackKind};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use crate::theme::{
    ACCENT, AUDIO_CLIP, GRID, LABEL_BG, RULER_BG, SUBTITLE_CLIP, TEXT, TEXT_DIM, TIMELINE_BG,
    TRACK_ROW_A, TRACK_ROW_B, VIDEO_CLIP, marker_color,
};

const LABEL_WIDTH: f32 = 168.0;
const RULER_HEIGHT: f32 = 28.0;
const TRACK_HEIGHT: f32 = 58.0;
const SNAP_DISTANCE_PX: f32 = 8.0;

/// An in-progress clip drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClipDrag {
    /// Track containing the dragged clip.
    pub track_id: TrackId,
    /// Dragged clip.
    pub clip_id: ClipId,
    /// Clip start when the drag began.
    pub origin_start: Frame,
    /// Pointer frame when the drag began.
    pub pointer_origin_frame: Frame,
    /// Whether the drag began with an additive-selection modifier.
    pub additive: bool,
}

/// Current clip and transition selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TimelineSelection {
    /// Selected clips and their owning tracks.
    pub clips: Vec<(TrackId, ClipId)>,
    /// Selected transition and owning track.
    pub transition: Option<(TrackId, TransitionId)>,
}

/// A user interaction produced by the timeline view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimelineAction {
    /// Move the playhead.
    Scrub(Frame),
    /// Select a clip and move the playhead.
    Select {
        /// Track containing the clip.
        track_id: TrackId,
        /// Selected clip.
        clip_id: ClipId,
        /// Frame under the pointer.
        frame: Frame,
        /// Whether Shift or Command was held.
        additive: bool,
    },
    /// Start dragging a clip.
    BeginClipDrag(ClipDrag),
    /// Select a transition.
    SelectTransition {
        /// Track containing the transition.
        track_id: TrackId,
        /// Selected transition.
        transition_id: TransitionId,
        /// Frame under the pointer.
        frame: Frame,
    },
    /// Finish dragging a clip at a new start frame.
    MoveClip {
        /// Track containing the clip.
        track_id: TrackId,
        /// Dragged clip.
        clip_id: ClipId,
        /// New timeline start.
        new_start: Frame,
    },
}

/// Returns a zoom level that fits the project duration into the viewport.
pub(crate) fn fit_pixels_per_second(
    available_width: f32,
    duration: Frame,
    frame_rate: FrameRate,
) -> f32 {
    let seconds = duration.as_seconds(frame_rate).max(1.0) as f32;
    let usable = (available_width - LABEL_WIDTH - 48.0).max(80.0);
    (usable / seconds).clamp(20.0, 240.0)
}

#[derive(Clone)]
struct TimelineGeometry {
    rect: Rect,
    timeline_left: f32,
    pixels_per_second: f32,
    frame_rate: FrameRate,
    selection: TimelineSelection,
}

/// Paints the timeline and returns any interaction.
pub(crate) fn show(
    ui: &mut egui::Ui,
    project: &Project,
    playhead: Frame,
    selection: TimelineSelection,
    pixels_per_second: f32,
    drag: Option<ClipDrag>,
    snap_enabled: bool,
) -> Option<TimelineAction> {
    let frame_rate = project.settings().frame_rate();
    let tracks = project.timeline().tracks();
    let duration_seconds = project
        .timeline()
        .duration()
        .as_seconds(frame_rate)
        .max(10.0);
    let viewport_width = ui.available_width();
    let total_width =
        (LABEL_WIDTH + duration_seconds as f32 * pixels_per_second + 48.0).max(viewport_width);
    let total_height = RULER_HEIGHT + tracks.len() as f32 * TRACK_HEIGHT + 8.0;

    let mut action = None;
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let (response, painter) =
                ui.allocate_painter(vec2(total_width, total_height), Sense::click_and_drag());
            let geometry = TimelineGeometry {
                rect: response.rect,
                timeline_left: response.rect.left() + LABEL_WIDTH,
                pixels_per_second,
                frame_rate,
                selection,
            };
            painter.rect_filled(geometry.rect, CornerRadius::ZERO, TIMELINE_BG);

            paint_ruler(&painter, &geometry, duration_seconds);
            if let Some(range) = project.timeline().work_range() {
                paint_work_range(&painter, &geometry, range);
            }
            for (index, track) in tracks.iter().enumerate() {
                paint_track(&painter, &geometry, index, track);
                paint_transitions(&painter, &geometry, index, track);
            }
            paint_markers(&painter, &geometry, project.timeline().markers());
            if let Some(range) = project.timeline().work_range() {
                paint_work_range_edges(&painter, &geometry, range);
            }
            if let Some(drag) = drag
                && let Some(pointer) = response
                    .hover_pos()
                    .or_else(|| response.interact_pointer_pos())
            {
                let (new_start, guide) =
                    dragged_start(project, playhead, drag, pointer.x, &geometry, snap_enabled);
                paint_ghost(&painter, &geometry, project, drag, new_start);
                if let Some(guide) = guide {
                    paint_snap_guide(&painter, &geometry, guide);
                }
            }
            paint_playhead(&painter, &geometry, playhead);

            if tracks.is_empty() {
                painter.text(
                    pos2(
                        geometry.rect.left() + LABEL_WIDTH + 20.0,
                        geometry.rect.top() + RULER_HEIGHT + 20.0,
                    ),
                    Align2::LEFT_TOP,
                    "No tracks yet. Add one from the timeline toolbar.",
                    FontId::proportional(13.0),
                    TEXT_DIM,
                );
            }

            if let Some(pointer) = response
                .interact_pointer_pos()
                .or_else(|| response.hover_pos())
            {
                let frame = frame_at(pointer.x, &geometry);
                if response.drag_started() {
                    if let Some((track_id, clip_id)) = clip_at(tracks, pointer, &geometry) {
                        let additive =
                            ui.input(|input| input.modifiers.shift || input.modifiers.command);
                        action = Some(TimelineAction::BeginClipDrag(ClipDrag {
                            track_id,
                            clip_id,
                            origin_start: project
                                .timeline()
                                .clip(track_id, clip_id)
                                .map_or(Frame::ZERO, |clip| clip.range().start()),
                            pointer_origin_frame: frame,
                            additive,
                        }));
                    }
                } else if response.drag_stopped() {
                    if let Some(drag) = drag {
                        let (new_start, _) = dragged_start(
                            project,
                            playhead,
                            drag,
                            pointer.x,
                            &geometry,
                            snap_enabled,
                        );
                        action = Some(TimelineAction::MoveClip {
                            track_id: drag.track_id,
                            clip_id: drag.clip_id,
                            new_start,
                        });
                    }
                } else if response.dragged() {
                    if drag.is_none() {
                        action = Some(TimelineAction::Scrub(frame));
                    }
                } else if response.clicked() {
                    if let Some(marker) =
                        marker_at(pointer, project.timeline().markers(), &geometry)
                    {
                        action = Some(TimelineAction::Scrub(marker.frame()));
                    } else if let Some((track_id, transition_id)) =
                        transition_at(tracks, pointer, &geometry)
                    {
                        action = Some(TimelineAction::SelectTransition {
                            track_id,
                            transition_id,
                            frame,
                        });
                    } else {
                        let additive =
                            ui.input(|input| input.modifiers.shift || input.modifiers.command);
                        action = clip_at(tracks, pointer, &geometry)
                            .map(|(track_id, clip_id)| TimelineAction::Select {
                                track_id,
                                clip_id,
                                frame,
                                additive,
                            })
                            .or(Some(TimelineAction::Scrub(frame)));
                    }
                }
            }
        });
    action
}

fn paint_work_range(painter: &egui::Painter, geometry: &TimelineGeometry, range: TimeRange) {
    let left = frame_x(range.start(), geometry).max(geometry.timeline_left);
    let right = frame_x(range.end(), geometry).min(geometry.rect.right());
    if right <= left {
        return;
    }
    let rect = Rect::from_min_max(
        pos2(left, geometry.rect.top() + RULER_HEIGHT),
        pos2(right, geometry.rect.bottom()),
    );
    painter.rect_filled(rect, CornerRadius::ZERO, ACCENT.gamma_multiply(0.08));
    painter.line_segment(
        [
            pos2(left, geometry.rect.top() + RULER_HEIGHT - 3.0),
            pos2(right, geometry.rect.top() + RULER_HEIGHT - 3.0),
        ],
        Stroke::new(2.0, ACCENT.gamma_multiply(0.65)),
    );
}

fn paint_work_range_edges(painter: &egui::Painter, geometry: &TimelineGeometry, range: TimeRange) {
    let top = geometry.rect.top() + RULER_HEIGHT;
    for (frame, label, align) in [
        (range.start(), "IN", Align2::LEFT_BOTTOM),
        (range.end(), "OUT", Align2::RIGHT_BOTTOM),
    ] {
        let x = frame_x(frame, geometry);
        if x < geometry.timeline_left - 1.0 || x > geometry.rect.right() + 1.0 {
            continue;
        }
        painter.line_segment(
            [pos2(x, top), pos2(x, geometry.rect.bottom())],
            Stroke::new(1.0, ACCENT.gamma_multiply(0.8)),
        );
        painter.text(
            pos2(x, top - 4.0),
            align,
            label,
            FontId::proportional(9.0),
            ACCENT,
        );
    }
}

fn frame_x(frame: Frame, geometry: &TimelineGeometry) -> f32 {
    geometry.timeline_left
        + frame.as_seconds(geometry.frame_rate) as f32 * geometry.pixels_per_second
}

fn paint_markers(painter: &egui::Painter, geometry: &TimelineGeometry, markers: &[Marker]) {
    let rect = geometry.rect;
    for marker in markers {
        let x = marker_x(marker, geometry);
        if x < geometry.timeline_left - 1.0 || x > rect.right() + 1.0 {
            continue;
        }
        let color = marker_color(marker.color());
        painter.line_segment(
            [pos2(x, rect.top() + 8.0), pos2(x, rect.bottom())],
            Stroke::new(1.0, color.gamma_multiply(0.65)),
        );
        painter.circle_filled(pos2(x, rect.top() + 8.0), 4.5, color);
        painter.text(
            pos2(x + 5.0, rect.top() + 14.0),
            Align2::LEFT_TOP,
            marker.name(),
            FontId::proportional(9.0),
            color,
        );
    }
}

fn marker_at<'a>(
    pointer: egui::Pos2,
    markers: &'a [Marker],
    geometry: &TimelineGeometry,
) -> Option<&'a Marker> {
    if pointer.y > geometry.rect.top() + RULER_HEIGHT {
        return None;
    }
    markers
        .iter()
        .find(|marker| (marker_x(marker, geometry) - pointer.x).abs() <= 5.0)
}

fn marker_x(marker: &Marker, geometry: &TimelineGeometry) -> f32 {
    geometry.timeline_left
        + marker.frame().as_seconds(geometry.frame_rate) as f32 * geometry.pixels_per_second
}

fn paint_ghost(
    painter: &egui::Painter,
    geometry: &TimelineGeometry,
    project: &Project,
    drag: ClipDrag,
    new_start: Frame,
) {
    let delta = i128::from(new_start.get()) - i128::from(drag.origin_start.get());
    let selections = if geometry.selection.clips.is_empty() {
        vec![(drag.track_id, drag.clip_id)]
    } else {
        geometry.selection.clips.clone()
    };
    for (track_id, clip_id) in selections {
        let Some((track, clip)) = project.timeline().find_clip(clip_id) else {
            continue;
        };
        if track.id() != track_id {
            continue;
        }
        let Some(index) = project
            .timeline()
            .tracks()
            .iter()
            .position(|track| track.id() == track_id)
        else {
            continue;
        };
        let candidate = i128::from(clip.range().start().get()) + delta;
        let Ok(candidate) = u64::try_from(candidate) else {
            continue;
        };
        let start = Frame::new(candidate).as_seconds(geometry.frame_rate) as f32
            * geometry.pixels_per_second;
        let row_top = geometry.rect.top() + RULER_HEIGHT + index as f32 * TRACK_HEIGHT;
        let duration = clip.range().duration().as_seconds(geometry.frame_rate) as f32
            * geometry.pixels_per_second;
        let clip_rect = Rect::from_min_size(
            pos2(geometry.timeline_left + start, row_top + 8.0),
            vec2(duration.max(2.0), TRACK_HEIGHT - 16.0),
        );
        painter.rect_filled(
            clip_rect,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(255, 255, 255, 38),
        );
        painter.rect_stroke(
            clip_rect,
            CornerRadius::same(4),
            Stroke::new(1.5, Color32::WHITE),
            StrokeKind::Inside,
        );
        painter.with_clip_rect(clip_rect.shrink(4.0)).text(
            pos2(clip_rect.left() + 5.0, clip_rect.top() + 4.0),
            Align2::LEFT_TOP,
            clip.name(),
            FontId::proportional(11.0),
            Color32::WHITE,
        );
    }
}

fn paint_snap_guide(painter: &egui::Painter, geometry: &TimelineGeometry, frame: Frame) {
    let x = geometry.timeline_left
        + frame.as_seconds(geometry.frame_rate) as f32 * geometry.pixels_per_second;
    if x < geometry.timeline_left - 1.0 || x > geometry.rect.right() + 1.0 {
        return;
    }
    let color = marker_color(MarkerColor::Yellow);
    painter.line_segment(
        [
            pos2(x, geometry.rect.top() + RULER_HEIGHT),
            pos2(x, geometry.rect.bottom()),
        ],
        Stroke::new(1.0, color),
    );
    painter.circle_filled(pos2(x, geometry.rect.top() + RULER_HEIGHT), 3.0, color);
}

fn dragged_start(
    project: &Project,
    playhead: Frame,
    drag: ClipDrag,
    pointer_x: f32,
    geometry: &TimelineGeometry,
    snap_enabled: bool,
) -> (Frame, Option<Frame>) {
    let Some(clip) = project.timeline().clip(drag.track_id, drag.clip_id) else {
        return (drag.origin_start, None);
    };
    let pointer_frame = frame_at(pointer_x, geometry);
    let delta = i128::from(pointer_frame.get()) - i128::from(drag.pointer_origin_frame.get());
    let candidate = i128::from(drag.origin_start.get()) + delta;
    let candidate = Frame::new(u64::try_from(candidate.max(0)).unwrap_or(u64::MAX));
    if !snap_enabled {
        return (candidate, None);
    }
    let threshold = (SNAP_DISTANCE_PX / geometry.pixels_per_second
        * geometry.frame_rate.fps() as f32)
        .round()
        .max(1.0) as u64;
    let targets = snap_targets(project, playhead, drag.clip_id);
    snap_start(candidate, clip.range().duration(), &targets, threshold)
}

fn snap_targets(project: &Project, playhead: Frame, exclude: ClipId) -> Vec<Frame> {
    let mut targets = vec![Frame::ZERO, playhead];
    targets.extend(project.timeline().markers().iter().map(Marker::frame));
    for track in project.timeline().tracks() {
        for clip in track.clips() {
            if clip.id() != exclude {
                targets.push(clip.range().start());
                targets.push(clip.range().end());
            }
        }
    }
    targets
}

fn snap_start(
    candidate: Frame,
    duration: Frame,
    targets: &[Frame],
    threshold: u64,
) -> (Frame, Option<Frame>) {
    let mut best: Option<(u64, Frame, Frame)> = None;
    for target in targets {
        let start_distance = candidate.get().abs_diff(target.get());
        consider_snap(&mut best, start_distance, *target, *target, threshold);
        if target.get() >= duration.get() {
            let end_distance = candidate
                .saturating_add(duration)
                .get()
                .abs_diff(target.get());
            consider_snap(
                &mut best,
                end_distance,
                target.saturating_sub(duration),
                *target,
                threshold,
            );
        }
    }
    match best {
        Some((_, start, guide)) => (start, Some(guide)),
        None => (candidate, None),
    }
}

fn consider_snap(
    best: &mut Option<(u64, Frame, Frame)>,
    distance: u64,
    start: Frame,
    guide: Frame,
    threshold: u64,
) {
    if distance <= threshold && best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
        *best = Some((distance, start, guide));
    }
}

fn paint_ruler(painter: &egui::Painter, geometry: &TimelineGeometry, duration_seconds: f64) {
    let rect = geometry.rect;
    let ruler_rect = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_HEIGHT));
    painter.rect_filled(ruler_rect, CornerRadius::ZERO, RULER_BG);
    painter.line_segment(
        [
            pos2(rect.left(), rect.top() + RULER_HEIGHT),
            pos2(rect.right(), rect.top() + RULER_HEIGHT),
        ],
        Stroke::new(1.0, GRID),
    );

    let step = if geometry.pixels_per_second < 40.0 {
        5
    } else if geometry.pixels_per_second < 100.0 {
        2
    } else {
        1
    };
    let last_second = duration_seconds.ceil() as u64 + step;
    let mut second = 0;
    while second <= last_second {
        let x = geometry.timeline_left + second as f32 * geometry.pixels_per_second;
        let major = second % step == 0;
        painter.line_segment(
            [
                pos2(x, rect.top() + if major { 6.0 } else { 16.0 }),
                pos2(x, rect.bottom()),
            ],
            Stroke::new(
                1.0,
                if major {
                    GRID
                } else {
                    GRID.gamma_multiply(0.55)
                },
            ),
        );
        if major {
            let label = geometry
                .frame_rate
                .timecode(Frame::from_seconds(second as f64, geometry.frame_rate));
            painter.text(
                pos2(x + 4.0, rect.top() + 4.0),
                Align2::LEFT_TOP,
                label.to_string(),
                FontId::monospace(10.0),
                TEXT_DIM,
            );
        }
        second += 1;
    }
}

fn paint_track(painter: &egui::Painter, geometry: &TimelineGeometry, index: usize, track: &Track) {
    let rect = geometry.rect;
    let row_top = rect.top() + RULER_HEIGHT + index as f32 * TRACK_HEIGHT;
    let row_rect =
        Rect::from_min_size(pos2(rect.left(), row_top), vec2(rect.width(), TRACK_HEIGHT));
    let row_fill = if index.is_multiple_of(2) {
        TRACK_ROW_A
    } else {
        TRACK_ROW_B
    };
    painter.rect_filled(row_rect, CornerRadius::ZERO, row_fill);

    let label_rect =
        Rect::from_min_size(pos2(rect.left(), row_top), vec2(LABEL_WIDTH, TRACK_HEIGHT));
    painter.rect_filled(label_rect, CornerRadius::ZERO, LABEL_BG);
    painter.text(
        pos2(label_rect.left() + 10.0, row_top + 9.0),
        Align2::LEFT_TOP,
        track.name(),
        FontId::proportional(13.0),
        TEXT,
    );
    let mut state = track.kind().label().to_owned();
    if track.muted() {
        state.push_str(" · muted");
    }
    if track.solo() {
        state.push_str(" · solo");
    }
    if track.locked() {
        state.push_str(" · locked");
    }
    painter.text(
        pos2(label_rect.left() + 10.0, row_top + 30.0),
        Align2::LEFT_TOP,
        state,
        FontId::proportional(10.0),
        TEXT_DIM,
    );

    let clip_color = match track.kind() {
        TrackKind::Video => VIDEO_CLIP,
        TrackKind::Audio => AUDIO_CLIP,
        TrackKind::Subtitle => SUBTITLE_CLIP,
    };
    for clip in track.clips() {
        let start = clip.range().start().as_seconds(geometry.frame_rate) as f32
            * geometry.pixels_per_second;
        let duration = clip.range().duration().as_seconds(geometry.frame_rate) as f32
            * geometry.pixels_per_second;
        let clip_rect = Rect::from_min_size(
            pos2(geometry.timeline_left + start, row_top + 8.0),
            vec2(duration.max(2.0), TRACK_HEIGHT - 16.0),
        );
        let fill = if clip.enabled() {
            clip_color
        } else {
            clip_color.gamma_multiply(0.38)
        };
        painter.rect_filled(clip_rect, CornerRadius::same(4), fill);
        if geometry.selection.clips.contains(&(track.id(), clip.id())) {
            painter.rect_stroke(
                clip_rect,
                CornerRadius::same(4),
                Stroke::new(2.0, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        painter.with_clip_rect(clip_rect.shrink(4.0)).text(
            pos2(clip_rect.left() + 5.0, clip_rect.top() + 4.0),
            Align2::LEFT_TOP,
            clip.name(),
            FontId::proportional(11.0),
            Color32::WHITE,
        );
        for effect in clip.effects() {
            for keyframes in effect.keyframes().values() {
                for keyframe in keyframes {
                    if keyframe.frame() < clip.source_start()
                        || keyframe.frame() >= clip.source_end()
                    {
                        continue;
                    }
                    let source_offset = keyframe
                        .frame()
                        .get()
                        .saturating_sub(clip.source_start().get());
                    let offset = Frame::new(source_offset).as_seconds(geometry.frame_rate) as f32
                        * geometry.pixels_per_second;
                    let x = clip_rect.left() + offset;
                    if x >= clip_rect.left() && x <= clip_rect.right() {
                        painter.circle_filled(pos2(x, clip_rect.bottom() - 5.0), 2.5, ACCENT);
                    }
                }
            }
        }
    }
}

fn paint_transitions(
    painter: &egui::Painter,
    geometry: &TimelineGeometry,
    index: usize,
    track: &Track,
) {
    let row_top = geometry.rect.top() + RULER_HEIGHT + index as f32 * TRACK_HEIGHT;
    for transition in track.transitions() {
        let Some((left, right)) = track.transition_clips(transition) else {
            continue;
        };
        let Some(window) = transition.window(left, right) else {
            continue;
        };
        let start = frame_x(window.start(), geometry);
        let end = frame_x(window.end(), geometry);
        let rect = Rect::from_min_max(
            pos2(start, row_top + 17.0),
            pos2(end.max(start + 6.0), row_top + TRACK_HEIGHT - 17.0),
        );
        let selected = geometry.selection.transition == Some((track.id(), transition.id()));
        painter.rect_filled(
            rect,
            CornerRadius::same(3),
            Color32::from_rgb(238, 166, 72).gamma_multiply(0.82),
        );
        if selected {
            painter.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(2.0, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        let label = if rect.width() >= 54.0 {
            transition.kind().label()
        } else {
            "×"
        };
        painter.with_clip_rect(rect.shrink(2.0)).text(
            pos2(rect.center().x, rect.center().y),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(9.0),
            Color32::from_rgb(32, 22, 8),
        );
    }
}

fn transition_at(
    tracks: &[Track],
    pointer: egui::Pos2,
    geometry: &TimelineGeometry,
) -> Option<(TrackId, TransitionId)> {
    for (index, track) in tracks.iter().enumerate() {
        let row_top = geometry.rect.top() + RULER_HEIGHT + index as f32 * TRACK_HEIGHT;
        if pointer.y < row_top || pointer.y >= row_top + TRACK_HEIGHT {
            continue;
        }
        for transition in track.transitions() {
            let Some((left, right)) = track.transition_clips(transition) else {
                continue;
            };
            let Some(window) = transition.window(left, right) else {
                continue;
            };
            let start = frame_x(window.start(), geometry);
            let end = frame_x(window.end(), geometry).max(start + 6.0);
            if pointer.x >= start && pointer.x <= end {
                return Some((track.id(), transition.id()));
            }
        }
    }
    None
}

fn paint_playhead(painter: &egui::Painter, geometry: &TimelineGeometry, playhead: Frame) {
    let rect = geometry.rect;
    let x = geometry.timeline_left
        + playhead.as_seconds(geometry.frame_rate) as f32 * geometry.pixels_per_second;
    if x < geometry.timeline_left - 1.0 || x > rect.right() + 1.0 {
        return;
    }
    painter.line_segment(
        [pos2(x, rect.top()), pos2(x, rect.bottom())],
        Stroke::new(2.0, ACCENT),
    );
    painter.circle_filled(pos2(x, rect.top() + 6.0), 5.0, ACCENT);
}

fn frame_at(x: f32, geometry: &TimelineGeometry) -> Frame {
    let seconds = ((x - geometry.timeline_left) / geometry.pixels_per_second).max(0.0) as f64;
    Frame::from_seconds(seconds, geometry.frame_rate)
}

fn clip_at(
    tracks: &[Track],
    pointer: egui::Pos2,
    geometry: &TimelineGeometry,
) -> Option<(TrackId, ClipId)> {
    for (index, track) in tracks.iter().enumerate() {
        let row_top = geometry.rect.top() + RULER_HEIGHT + index as f32 * TRACK_HEIGHT;
        if pointer.y < row_top || pointer.y >= row_top + TRACK_HEIGHT {
            continue;
        }
        for clip in track.clips() {
            let start = geometry.timeline_left
                + clip.range().start().as_seconds(geometry.frame_rate) as f32
                    * geometry.pixels_per_second;
            let end = geometry.timeline_left
                + clip.range().end().as_seconds(geometry.frame_rate) as f32
                    * geometry.pixels_per_second;
            if pointer.x >= start && pointer.x <= end {
                return Some((track.id(), clip.id()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_start_snaps_to_a_nearby_target() {
        let (start, guide) = snap_start(Frame::new(98), Frame::new(10), &[Frame::new(100)], 3);
        assert_eq!(start, Frame::new(100));
        assert_eq!(guide, Some(Frame::new(100)));
    }

    #[test]
    fn clip_end_snaps_to_a_nearby_target() {
        let (start, guide) = snap_start(Frame::new(91), Frame::new(10), &[Frame::new(100)], 3);
        assert_eq!(start, Frame::new(90));
        assert_eq!(guide, Some(Frame::new(100)));
    }

    #[test]
    fn zoom_to_fit_uses_the_available_width() {
        let fit = fit_pixels_per_second(1_000.0, Frame::new(900), FrameRate::fps_30());
        assert!((fit - 26.133).abs() < 0.01);
        assert_eq!(
            fit_pixels_per_second(200.0, Frame::new(900), FrameRate::fps_30()),
            20.0
        );
    }

    #[test]
    fn distant_targets_do_not_snap() {
        let (start, guide) = snap_start(Frame::new(80), Frame::new(10), &[Frame::new(100)], 3);
        assert_eq!(start, Frame::new(80));
        assert_eq!(guide, None);
    }
}
