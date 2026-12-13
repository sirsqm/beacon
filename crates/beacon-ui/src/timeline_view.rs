//! Interactive timeline painting and hit testing.

use beacon_core::{ClipId, Frame, FrameRate, TrackId};
use beacon_project::Project;
use beacon_timeline::{Track, TrackKind};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use crate::theme::{
    ACCENT, AUDIO_CLIP, GRID, LABEL_BG, RULER_BG, SUBTITLE_CLIP, TEXT, TEXT_DIM, TIMELINE_BG,
    TRACK_ROW_A, TRACK_ROW_B, VIDEO_CLIP,
};

const LABEL_WIDTH: f32 = 168.0;
const RULER_HEIGHT: f32 = 28.0;
const TRACK_HEIGHT: f32 = 58.0;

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
    },
}

#[derive(Clone, Copy)]
struct TimelineGeometry {
    rect: Rect,
    timeline_left: f32,
    pixels_per_second: f32,
    frame_rate: FrameRate,
    selected: Option<(TrackId, ClipId)>,
}

/// Paints the timeline and returns any interaction.
pub(crate) fn show(
    ui: &mut egui::Ui,
    project: &Project,
    playhead: Frame,
    selected: Option<(TrackId, ClipId)>,
    pixels_per_second: f32,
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
                selected,
            };
            painter.rect_filled(geometry.rect, CornerRadius::ZERO, TIMELINE_BG);

            paint_ruler(&painter, geometry, duration_seconds);
            for (index, track) in tracks.iter().enumerate() {
                paint_track(&painter, geometry, index, track);
            }
            paint_playhead(&painter, geometry, playhead);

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

            if let Some(pointer) = response.interact_pointer_pos() {
                let frame = frame_at(pointer.x, geometry);
                if response.clicked() {
                    action = clip_at(tracks, pointer, geometry)
                        .map(|(track_id, clip_id)| TimelineAction::Select {
                            track_id,
                            clip_id,
                            frame,
                        })
                        .or(Some(TimelineAction::Scrub(frame)));
                } else if response.dragged() {
                    action = Some(TimelineAction::Scrub(frame));
                }
            }
        });
    action
}

fn paint_ruler(painter: &egui::Painter, geometry: TimelineGeometry, duration_seconds: f64) {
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

fn paint_track(painter: &egui::Painter, geometry: TimelineGeometry, index: usize, track: &Track) {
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
        if geometry.selected == Some((track.id(), clip.id())) {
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
    }
}

fn paint_playhead(painter: &egui::Painter, geometry: TimelineGeometry, playhead: Frame) {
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

fn frame_at(x: f32, geometry: TimelineGeometry) -> Frame {
    let seconds = ((x - geometry.timeline_left) / geometry.pixels_per_second).max(0.0) as f64;
    Frame::from_seconds(seconds, geometry.frame_rate)
}

fn clip_at(
    tracks: &[Track],
    pointer: egui::Pos2,
    geometry: TimelineGeometry,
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
