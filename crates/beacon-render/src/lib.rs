//! Frame planning and CPU compositing.
//!
//! The render planner turns the project model into an explicit, ordered set of
//! layers for a single frame. The CPU compositor is the reference renderer; a
//! future GPU renderer can consume the same plan without understanding timeline
//! semantics.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use beacon_core::{AssetId, ClipId, Frame, FrameRate, Resolution, TrackId};
use beacon_effects::{EffectInstance, ParameterValue};
use beacon_media::{DecodedFrame, MediaBackend, MediaError};
use beacon_project::Project;
use beacon_timeline::TrackKind;
use serde::{Deserialize, Serialize};
use thiserror::Error;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RenderRequest {
    /// Timeline frame to render.
    pub frame: Frame,
    /// Output resolution.
    pub output: Resolution,
    /// Preview quality used to derive the output.
    pub quality: PreviewQuality,
    /// Timeline frame rate used to map source frames to seconds.
    pub frame_rate: FrameRate,
}

impl RenderRequest {
    /// Creates a request at the requested preview quality.
    #[must_use]
    pub fn preview(project: &Project, frame: Frame, quality: PreviewQuality) -> Self {
        Self {
            frame,
            output: quality.resolution(project.settings().resolution()),
            quality,
            frame_rate: project.settings().frame_rate(),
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

/// A source of decoded video frames used by the compositor.
pub trait FrameSource {
    /// Backend-specific error type.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Decodes one source frame at the requested output resolution.
    fn frame(
        &mut self,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, Self::Error>;
}

/// A [`FrameSource`] backed by a [`MediaBackend`] and the project media paths.
pub struct MediaFrameSource {
    backend: Arc<dyn MediaBackend>,
    paths: HashMap<AssetId, PathBuf>,
}

impl MediaFrameSource {
    /// Creates a frame source for the supplied asset paths.
    #[must_use]
    pub fn new(backend: Arc<dyn MediaBackend>, paths: HashMap<AssetId, PathBuf>) -> Self {
        Self { backend, paths }
    }

    /// Replaces the asset path map after a project change.
    pub fn set_paths(&mut self, paths: HashMap<AssetId, PathBuf>) {
        self.paths = paths;
    }
}

impl FrameSource for MediaFrameSource {
    type Error = MediaError;

    fn frame(
        &mut self,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, Self::Error> {
        let path = self
            .paths
            .get(&asset_id)
            .ok_or(MediaError::AssetNotFound(asset_id))?;
        self.backend
            .decode_frame(path, source_frame.as_seconds(frame_rate), output)
    }
}

/// Errors produced by the CPU compositor.
#[derive(Debug, Error)]
pub enum RenderError<E>
where
    E: std::error::Error + Send + Sync + 'static,
{
    /// A layer frame could not be decoded.
    #[error("failed to decode a video layer: {0}")]
    Source(E),
    /// A decoded frame did not match the requested output resolution.
    #[error(
        "decoded layer is {actual_width}x{actual_height}, expected {expected_width}x{expected_height}"
    )]
    ResolutionMismatch {
        /// Actual width.
        actual_width: u32,
        /// Actual height.
        actual_height: u32,
        /// Expected width.
        expected_width: u32,
        /// Expected height.
        expected_height: u32,
    },
    /// The composited output could not be wrapped in a decoded frame.
    #[error("failed to construct rendered frame: {0}")]
    Output(MediaError),
}

impl<S> FrameSource for &mut S
where
    S: FrameSource,
{
    type Error = S::Error;

    fn frame(
        &mut self,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, Self::Error> {
        (**self).frame(asset_id, source_frame, output, frame_rate)
    }
}

/// CPU compositor that blends decoded layers bottom to top.
pub struct CpuCompositor<S> {
    source: S,
}

impl<S> CpuCompositor<S> {
    /// Creates a compositor around a frame source.
    #[must_use]
    pub const fn new(source: S) -> Self {
        Self { source }
    }

    /// Returns the frame source.
    #[must_use]
    pub const fn source(&self) -> &S {
        &self.source
    }

    /// Returns the frame source mutably.
    pub fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }
}

impl<S> CpuCompositor<S>
where
    S: FrameSource,
{
    /// Composites a plan into an RGBA frame.
    pub fn render(
        &mut self,
        request: &RenderRequest,
        plan: &RenderPlan,
    ) -> Result<DecodedFrame, RenderError<S::Error>> {
        let width = request.output.width() as usize;
        let height = request.output.height() as usize;
        let mut output = vec![0_u8; width * height * 4];
        for pixel in output.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }

        for layer in &plan.video_layers {
            let frame = self
                .source
                .frame(
                    layer.asset_id,
                    layer.source_frame,
                    request.output,
                    request.frame_rate,
                )
                .map_err(RenderError::Source)?;
            let resolution = frame.resolution();
            if resolution != request.output {
                return Err(RenderError::ResolutionMismatch {
                    actual_width: resolution.width(),
                    actual_height: resolution.height(),
                    expected_width: request.output.width(),
                    expected_height: request.output.height(),
                });
            }
            blend_layer(&mut output, frame.rgba(), layer, layer.source_frame);
        }

        DecodedFrame::new(request.frame, request.output, output).map_err(RenderError::Output)
    }
}

fn blend_layer(output: &mut [u8], source: &[u8], layer: &VideoLayer, source_frame: Frame) {
    let mut opacity = 1.0_f32;
    let mut brightness = 0.0_f32;
    let mut saturation = 1.0_f32;
    for effect in &layer.effects {
        if !effect.enabled() {
            continue;
        }
        let amount = effect
            .value_at("amount", source_frame)
            .and_then(|value| match value {
                ParameterValue::Float(value) => Some(value as f32),
                _ => None,
            });
        match effect.effect_type().as_str() {
            "opacity" => opacity *= amount.unwrap_or(1.0).clamp(0.0, 1.0),
            "brightness" => brightness += amount.unwrap_or(0.0).clamp(-1.0, 1.0),
            "saturation" => saturation *= amount.unwrap_or(1.0).clamp(0.0, 2.0),
            _ => {},
        }
    }

    let (destination_pixels, _) = output.as_chunks_mut::<4>();
    let (source_pixels, _) = source.as_chunks::<4>();
    for (destination, source_pixel) in destination_pixels.iter_mut().zip(source_pixels) {
        let mut red = f32::from(source_pixel[0]);
        let mut green = f32::from(source_pixel[1]);
        let mut blue = f32::from(source_pixel[2]);
        if brightness != 0.0 {
            red += brightness * 255.0;
            green += brightness * 255.0;
            blue += brightness * 255.0;
        }
        if saturation != 1.0 {
            let luma = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
            red = luma + (red - luma) * saturation;
            green = luma + (green - luma) * saturation;
            blue = luma + (blue - luma) * saturation;
        }
        let alpha = f32::from(source_pixel[3]) / 255.0 * opacity;
        if alpha <= 0.0 {
            continue;
        }
        let inverse = 1.0 - alpha;
        destination[0] = (red * alpha + f32::from(destination[0]) * inverse)
            .clamp(0.0, 255.0)
            .round() as u8;
        destination[1] = (green * alpha + f32::from(destination[1]) * inverse)
            .clamp(0.0, 255.0)
            .round() as u8;
        destination[2] = (blue * alpha + f32::from(destination[2]) * inverse)
            .clamp(0.0, 255.0)
            .round() as u8;
        destination[3] = 255;
    }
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

    struct SolidSource {
        colors: HashMap<AssetId, [u8; 4]>,
    }

    impl FrameSource for SolidSource {
        type Error = MediaError;

        fn frame(
            &mut self,
            asset_id: AssetId,
            _source_frame: Frame,
            output: Resolution,
            _frame_rate: FrameRate,
        ) -> Result<DecodedFrame, Self::Error> {
            let color = self
                .colors
                .get(&asset_id)
                .copied()
                .unwrap_or([0, 0, 0, 255]);
            let mut rgba = Vec::with_capacity(output.pixel_count() as usize * 4);
            for _ in 0..output.pixel_count() {
                rgba.extend_from_slice(&color);
            }
            DecodedFrame::new(Frame::ZERO, output, rgba)
        }
    }

    fn solid_source(colors: &[(AssetId, [u8; 4])]) -> SolidSource {
        SolidSource {
            colors: colors.iter().copied().collect(),
        }
    }

    fn layer(asset_id: AssetId, effects: Vec<EffectInstance>) -> VideoLayer {
        VideoLayer {
            track_id: TrackId::new(),
            clip_id: ClipId::new(),
            asset_id,
            source_frame: Frame::ZERO,
            effects,
        }
    }

    #[test]
    fn compositor_blends_layers_bottom_to_top() {
        let bottom = AssetId::new();
        let top = AssetId::new();
        let source = solid_source(&[(bottom, [255, 0, 0, 255]), (top, [0, 0, 255, 255])]);
        let mut compositor = CpuCompositor::new(source);
        let output = Resolution::new(2, 2).expect("resolution");
        let request = RenderRequest {
            frame: Frame::ZERO,
            output,
            quality: PreviewQuality::Full,
            frame_rate: FrameRate::fps_30(),
        };
        let plan = RenderPlan {
            frame: Frame::ZERO,
            video_layers: vec![layer(bottom, Vec::new()), layer(top, Vec::new())],
            audio_layers: Vec::new(),
        };
        let frame = compositor.render(&request, &plan).expect("render");
        assert_eq!(
            frame.rgba(),
            &[
                0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255
            ]
        );
    }

    #[test]
    fn compositor_applies_opacity_from_a_static_parameter() {
        let bottom = AssetId::new();
        let top = AssetId::new();
        let source = solid_source(&[(bottom, [0, 0, 0, 255]), (top, [255, 0, 0, 255])]);
        let mut compositor = CpuCompositor::new(source);
        let output = Resolution::new(1, 1).expect("resolution");
        let request = RenderRequest {
            frame: Frame::ZERO,
            output,
            quality: PreviewQuality::Full,
            frame_rate: FrameRate::fps_30(),
        };
        let mut opacity = EffectInstance::from_definition(
            &beacon_effects::builtin_effects()
                .into_iter()
                .find(|effect| effect.id.as_str() == "opacity")
                .expect("opacity"),
        );
        opacity.set_parameter("amount", ParameterValue::Float(0.5));
        let plan = RenderPlan {
            frame: Frame::ZERO,
            video_layers: vec![layer(bottom, Vec::new()), layer(top, vec![opacity])],
            audio_layers: Vec::new(),
        };
        let frame = compositor.render(&request, &plan).expect("render");
        assert_eq!(frame.rgba(), &[128, 0, 0, 255]);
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
