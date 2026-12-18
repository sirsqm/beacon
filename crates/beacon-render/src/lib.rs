//! Frame planning and rendering interfaces.
//!
//! The render planner turns the project model into an explicit, ordered set of
//! layers for a single frame. A GPU or CPU renderer consumes that plan without
//! needing to understand timeline semantics.

#![forbid(unsafe_code)]

use beacon_core::{AssetId, ClipId, Frame, Resolution, TrackId};
use beacon_effects::EffectInstance;
use beacon_project::Project;
use beacon_timeline::TrackKind;
use serde::{Deserialize, Serialize};

/// Preview quality, expressed as a scale of the project resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewQuality {
    /// Quarter resolution for fast scrubbing.
    Draft,
    /// Half resolution for interactive editing.
    Half,
    /// Full project resolution.
    #[default]
    Full,
}

impl PreviewQuality {
    /// Returns the linear scale factor.
    #[must_use]
    pub const fn scale(self) -> f32 {
        match self {
            Self::Draft => 0.25,
            Self::Half => 0.5,
            Self::Full => 1.0,
        }
    }

    /// Applies the quality scale to a resolution.
    #[must_use]
    pub fn resolution(self, resolution: Resolution) -> Resolution {
        let scale = f64::from(self.scale());
        let width = (f64::from(resolution.width()) * scale).round().max(1.0) as u32;
        let height = (f64::from(resolution.height()) * scale).round().max(1.0) as u32;
        Resolution::new(width, height).unwrap_or(resolution)
    }
}

/// A request to render one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderRequest {
    /// Timeline frame to render.
    pub frame: Frame,
    /// Output resolution.
    pub output: Resolution,
    /// Preview quality used to derive the output.
    pub quality: PreviewQuality,
}

impl RenderRequest {
    /// Creates a request at the requested preview quality.
    #[must_use]
    pub fn preview(project: &Project, frame: Frame, quality: PreviewQuality) -> Self {
        Self {
            frame,
            output: quality.resolution(project.settings().resolution()),
            quality,
        }
    }
}

/// A visual layer in a render plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoLayer {
    /// Track that owns the clip.
    pub track_id: TrackId,
    /// Clip being rendered.
    pub clip_id: ClipId,
    /// Source asset.
    pub asset_id: AssetId,
    /// Frame of the source asset to sample.
    pub source_frame: Frame,
    /// Effect chain, in application order.
    pub effects: Vec<EffectInstance>,
}

/// An audio layer in a render plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioLayer {
    /// Track that owns the clip.
    pub track_id: TrackId,
    /// Clip being mixed.
    pub clip_id: ClipId,
    /// Source asset.
    pub asset_id: AssetId,
    /// Frame of the source asset to sample.
    pub source_frame: Frame,
    /// Effect chain, in application order.
    pub effects: Vec<EffectInstance>,
}

/// The ordered layers required to render one frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderPlan {
    /// Timeline frame.
    pub frame: Frame,
    /// Visual layers from bottom to top.
    pub video_layers: Vec<VideoLayer>,
    /// Audio layers to mix.
    pub audio_layers: Vec<AudioLayer>,
}

impl RenderPlan {
    /// Returns `true` when the plan contains no layers.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.video_layers.is_empty() && self.audio_layers.is_empty()
    }
}

/// Builds an ordered render plan for a timeline frame.
#[must_use]
pub fn plan_frame(project: &Project, frame: Frame) -> RenderPlan {
    let mut plan = RenderPlan {
        frame,
        ..RenderPlan::default()
    };
    let any_solo = project.timeline().tracks().iter().any(|track| track.solo());
    for track in project.timeline().tracks() {
        if track.muted() || (any_solo && !track.solo()) {
            continue;
        }
        for clip in track.clips_at(frame) {
            if !clip.enabled() {
                continue;
            }
            let source_frame = clip
                .source_start()
                .saturating_add(frame.saturating_sub(clip.range().start()));
            match track.kind() {
                TrackKind::Video => plan.video_layers.push(VideoLayer {
                    track_id: track.id(),
                    clip_id: clip.id(),
                    asset_id: clip.asset_id(),
                    source_frame,
                    effects: clip.effects().to_vec(),
                }),
                TrackKind::Audio => plan.audio_layers.push(AudioLayer {
                    track_id: track.id(),
                    clip_id: clip.id(),
                    asset_id: clip.asset_id(),
                    source_frame,
                    effects: clip.effects().to_vec(),
                }),
                TrackKind::Subtitle => {},
            }
        }
    }
    plan
}

/// A backend capable of rendering a [`RenderPlan`].
pub trait FrameRenderer {
    /// Backend-specific error type.
    type Error;

    /// Renders a plan into the backend's target.
    fn render(&mut self, request: &RenderRequest, plan: &RenderPlan) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::{AssetId, TimeRange};
    use beacon_media::{MediaAsset, MediaKind};
    use beacon_project::ProjectSettings;
    use beacon_timeline::{Clip, TrackKind};

    fn project_with_clip(kind: TrackKind) -> (Project, TrackId, ClipId) {
        let mut project = Project::new("Render", ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "asset.mp4",
            "media/asset.mp4",
            MediaKind::Video,
        )
        .expect("asset");
        let asset_id = asset.id();
        project.add_asset(asset).expect("asset");
        let track = project
            .timeline_mut()
            .add_track("Track", kind)
            .expect("track");
        let clip = Clip::new(
            asset_id,
            "clip",
            TimeRange::new(Frame::new(10), Frame::new(100)),
            Frame::new(50),
        )
        .expect("clip");
        let clip_id = project.timeline_mut().add_clip(track, clip).expect("clip");
        (project, track, clip_id)
    }

    #[test]
    fn plan_maps_source_frames() {
        let (project, track, clip_id) = project_with_clip(TrackKind::Video);
        let plan = plan_frame(&project, Frame::new(25));
        assert_eq!(plan.video_layers.len(), 1);
        let layer = &plan.video_layers[0];
        assert_eq!(layer.track_id, track);
        assert_eq!(layer.clip_id, clip_id);
        assert_eq!(layer.source_frame, Frame::new(65));
        assert!(plan.audio_layers.is_empty());
    }

    #[test]
    fn muted_tracks_and_disabled_clips_are_skipped() {
        let (mut project, track, clip_id) = project_with_clip(TrackKind::Video);
        project
            .timeline_mut()
            .set_clip_enabled(track, clip_id, false)
            .expect("disable");
        assert!(plan_frame(&project, Frame::new(25)).is_empty());
        project
            .timeline_mut()
            .set_clip_enabled(track, clip_id, true)
            .expect("enable");
        project
            .timeline_mut()
            .set_track_muted(track, true)
            .expect("mute");
        assert!(plan_frame(&project, Frame::new(25)).is_empty());
    }

    #[test]
    fn solo_tracks_isolate_layers() {
        let (mut project, track, _) = project_with_clip(TrackKind::Video);
        let other = project
            .timeline_mut()
            .add_track("Other", TrackKind::Video)
            .expect("track");
        let asset_id = project.media().iter().next().expect("asset").id();
        let clip = Clip::new(
            asset_id,
            "other",
            TimeRange::new(Frame::new(10), Frame::new(100)),
            Frame::ZERO,
        )
        .expect("clip");
        project.timeline_mut().add_clip(other, clip).expect("clip");
        project
            .timeline_mut()
            .set_track_solo(track, true)
            .expect("solo");
        let plan = plan_frame(&project, Frame::new(25));
        assert_eq!(plan.video_layers.len(), 1);
        assert_eq!(plan.video_layers[0].track_id, track);
    }

    #[test]
    fn audio_tracks_produce_audio_layers() {
        let (project, _, _) = project_with_clip(TrackKind::Audio);
        let plan = plan_frame(&project, Frame::new(10));
        assert_eq!(plan.audio_layers.len(), 1);
        assert!(plan.video_layers.is_empty());
    }

    #[test]
    fn preview_quality_scales_resolution() {
        assert_eq!(
            PreviewQuality::Draft.resolution(Resolution::hd_1080p()),
            Resolution::new(480, 270).expect("resolution")
        );
        assert_eq!(
            PreviewQuality::Half.resolution(Resolution::hd_1080p()),
            Resolution::new(960, 540).expect("resolution")
        );
        assert_eq!(
            PreviewQuality::Full.resolution(Resolution::hd_1080p()),
            Resolution::hd_1080p()
        );
    }
}
