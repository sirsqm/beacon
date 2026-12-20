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
use beacon_media::{DecodedFrame, MediaBackend, MediaError, StreamingVideoDecoder};
use beacon_project::Project;
use beacon_timeline::TrackKind;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Per-channel histogram of an RGBA frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaHistogram {
    /// Red channel counts.
    pub red: [u32; 256],
    /// Green channel counts.
    pub green: [u32; 256],
    /// Blue channel counts.
    pub blue: [u32; 256],
    /// Rec. 709 luma counts.
    pub luma: [u32; 256],
}

impl Default for RgbaHistogram {
    fn default() -> Self {
        Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
            luma: [0; 256],
        }
    }
}

impl RgbaHistogram {
    /// Builds a histogram from an RGBA byte buffer.
    #[must_use]
    pub fn from_rgba(rgba: &[u8]) -> Self {
        let mut histogram = Self::default();
        for pixel in rgba.as_chunks::<4>().0 {
            let red = pixel[0] as usize;
            let green = pixel[1] as usize;
            let blue = pixel[2] as usize;
            let luma = (0.2126 * f32::from(pixel[0])
                + 0.7152 * f32::from(pixel[1])
                + 0.0722 * f32::from(pixel[2]))
            .clamp(0.0, 255.0)
            .round() as usize;
            histogram.red[red] += 1;
            histogram.green[green] += 1;
            histogram.blue[blue] += 1;
            histogram.luma[luma] += 1;
        }
        histogram
    }

    /// Returns the largest bucket count across every channel.
    #[must_use]
    pub fn max(&self) -> u32 {
        self.red
            .iter()
            .chain(self.green.iter())
            .chain(self.blue.iter())
            .chain(self.luma.iter())
            .copied()
            .max()
            .unwrap_or(0)
    }
}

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
    /// Layer opacity before clip effects are applied.
    #[serde(default = "default_layer_opacity")]
    pub opacity: f32,
    /// Effect chain, in application order.
    pub effects: Vec<EffectInstance>,
}

fn default_layer_opacity() -> f32 {
    1.0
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
        match track.kind() {
            TrackKind::Video => plan.video_layers.extend(plan_video_track(track, frame)),
            TrackKind::Audio => {
                for clip in track.clips_at(frame) {
                    if !clip.enabled() {
                        continue;
                    }
                    plan.audio_layers.push(AudioLayer {
                        track_id: track.id(),
                        clip_id: clip.id(),
                        asset_id: clip.asset_id(),
                        source_frame: source_frame(clip, frame),
                        effects: clip.effects().to_vec(),
                    });
                }
            },
            TrackKind::Subtitle => {},
        }
    }
    plan
}

fn source_frame(clip: &beacon_timeline::Clip, frame: Frame) -> Frame {
    clip.source_start()
        .saturating_add(frame.saturating_sub(clip.range().start()))
}

fn plan_video_track(track: &beacon_timeline::Track, frame: Frame) -> Vec<VideoLayer> {
    let mut layers = track
        .clips_at(frame)
        .filter(|clip| clip.enabled())
        .map(|clip| VideoLayer {
            track_id: track.id(),
            clip_id: clip.id(),
            asset_id: clip.asset_id(),
            source_frame: source_frame(clip, frame),
            opacity: 1.0,
            effects: clip.effects().to_vec(),
        })
        .collect::<Vec<_>>();

    for transition in track.transitions_at(frame) {
        let Some((left, right)) = track.transition_clips(transition) else {
            continue;
        };
        if !left.enabled() || !right.enabled() {
            continue;
        }
        let Some(progress) = transition.progress(left, right, frame) else {
            continue;
        };
        layers.retain(|layer| layer.clip_id != left.id() && layer.clip_id != right.id());
        let incoming_source = right
            .source_start()
            .saturating_sub(right.range().start().saturating_sub(frame));
        if progress < 1.0 {
            layers.push(VideoLayer {
                track_id: track.id(),
                clip_id: left.id(),
                asset_id: left.asset_id(),
                source_frame: source_frame(left, frame),
                opacity: 1.0 - progress,
                effects: left.effects().to_vec(),
            });
        }
        if progress > 0.0 {
            layers.push(VideoLayer {
                track_id: track.id(),
                clip_id: right.id(),
                asset_id: right.asset_id(),
                source_frame: incoming_source,
                opacity: progress,
                effects: right.effects().to_vec(),
            });
        }
    }
    layers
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

    /// Decodes a source frame for a specific timeline clip.
    ///
    /// The clip identifier lets streaming sources keep independent decoders for
    /// clips that share an asset but sample different source ranges.
    fn frame_for_clip(
        &mut self,
        _clip_id: ClipId,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, Self::Error> {
        self.frame(asset_id, source_frame, output, frame_rate)
    }
}

const MAX_STREAMING_DECODERS: usize = 8;
const MAX_STREAM_SKIP_FRAMES: u64 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum StreamKey {
    Clip(ClipId),
    Asset(AssetId),
}

type StreamCacheKey = (StreamKey, Resolution, FrameRate);

struct CachedStream {
    decoder: Option<Box<dyn StreamingVideoDecoder>>,
    last_used: u64,
}

/// A [`FrameSource`] backed by a [`MediaBackend`] and the project media paths.
pub struct MediaFrameSource {
    backend: Arc<dyn MediaBackend>,
    paths: HashMap<AssetId, PathBuf>,
    streams: HashMap<StreamCacheKey, CachedStream>,
    tick: u64,
}

impl MediaFrameSource {
    /// Creates a frame source for the supplied asset paths.
    #[must_use]
    pub fn new(backend: Arc<dyn MediaBackend>, paths: HashMap<AssetId, PathBuf>) -> Self {
        Self {
            backend,
            paths,
            streams: HashMap::new(),
            tick: 0,
        }
    }

    /// Replaces the asset path map after a project change.
    pub fn set_paths(&mut self, paths: HashMap<AssetId, PathBuf>) {
        if self.paths != paths {
            self.paths = paths;
            self.streams.clear();
        }
    }

    fn frame_for_key(
        &mut self,
        key: StreamKey,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, MediaError> {
        let path = self
            .paths
            .get(&asset_id)
            .cloned()
            .ok_or(MediaError::AssetNotFound(asset_id))?;
        let cache_key = (key, output, frame_rate);
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        if let Some(entry) = self.streams.get_mut(&cache_key) {
            entry.last_used = tick;
            if let Some(decoder) = &mut entry.decoder {
                let result = decode_from_stream(decoder.as_mut(), source_frame);
                if result.is_err() {
                    self.streams.remove(&cache_key);
                }
                return result;
            }
            return self
                .backend
                .decode_frame(&path, source_frame.as_seconds(frame_rate), output);
        }

        let backend = Arc::clone(&self.backend);
        match backend.open_video_stream(&path, output, frame_rate, source_frame) {
            Ok(mut decoder) => {
                let frame = decoder.decode_next()?;
                self.streams.insert(
                    cache_key,
                    CachedStream {
                        decoder: Some(decoder),
                        last_used: tick,
                    },
                );
                self.evict_streams(cache_key);
                Ok(frame)
            },
            Err(MediaError::StreamingUnavailable) => {
                self.streams.insert(
                    cache_key,
                    CachedStream {
                        decoder: None,
                        last_used: tick,
                    },
                );
                self.evict_streams(cache_key);
                backend.decode_frame(&path, source_frame.as_seconds(frame_rate), output)
            },
            Err(error) => Err(error),
        }
    }

    fn evict_streams(&mut self, keep: StreamCacheKey) {
        while self.streams.len() > MAX_STREAMING_DECODERS {
            let oldest = self
                .streams
                .iter()
                .filter(|(key, _)| **key != keep)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else {
                break;
            };
            self.streams.remove(&oldest);
        }
    }
}

fn decode_from_stream(
    decoder: &mut dyn StreamingVideoDecoder,
    source_frame: Frame,
) -> Result<DecodedFrame, MediaError> {
    let next = decoder.next_frame();
    if source_frame < next {
        decoder.seek(source_frame)?;
    } else if source_frame > next {
        let skip = source_frame.get().saturating_sub(next.get());
        if skip <= MAX_STREAM_SKIP_FRAMES {
            for _ in 0..skip {
                let _ = decoder.decode_next()?;
            }
        } else {
            decoder.seek(source_frame)?;
        }
    }
    let frame = decoder.decode_next()?;
    if frame.frame() != source_frame {
        return Err(MediaError::InvalidMedia(format!(
            "stream returned frame {}, expected {source_frame}",
            frame.frame()
        )));
    }
    Ok(frame)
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
        self.frame_for_key(
            StreamKey::Asset(asset_id),
            asset_id,
            source_frame,
            output,
            frame_rate,
        )
    }

    fn frame_for_clip(
        &mut self,
        clip_id: ClipId,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, Self::Error> {
        self.frame_for_key(
            StreamKey::Clip(clip_id),
            asset_id,
            source_frame,
            output,
            frame_rate,
        )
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

    fn frame_for_clip(
        &mut self,
        clip_id: ClipId,
        asset_id: AssetId,
        source_frame: Frame,
        output: Resolution,
        frame_rate: FrameRate,
    ) -> Result<DecodedFrame, Self::Error> {
        (**self).frame_for_clip(clip_id, asset_id, source_frame, output, frame_rate)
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
                .frame_for_clip(
                    layer.clip_id,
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
            blend_layer(
                &mut output,
                frame.rgba(),
                width,
                height,
                layer,
                layer.source_frame,
            );
        }

        DecodedFrame::new(request.frame, request.output, output).map_err(RenderError::Output)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Transform {
    x: f32,
    y: f32,
    scale: f32,
    rotation: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
        }
    }
}

impl Transform {
    fn is_identity(self) -> bool {
        self.x == 0.0 && self.y == 0.0 && self.scale == 1.0 && self.rotation == 0.0
    }
}

fn effect_float(effect: &EffectInstance, key: &str, frame: Frame, default: f32) -> f32 {
    effect
        .value_at(key, frame)
        .and_then(|value| match value {
            ParameterValue::Float(value) => Some(value as f32),
            _ => None,
        })
        .unwrap_or(default)
}

fn blend_layer(
    output: &mut [u8],
    source: &[u8],
    width: usize,
    height: usize,
    layer: &VideoLayer,
    source_frame: Frame,
) {
    let mut opacity = layer.opacity.clamp(0.0, 1.0);
    let mut brightness = 0.0_f32;
    let mut saturation = 1.0_f32;
    let mut transform = Transform::default();
    for effect in &layer.effects {
        if !effect.enabled() {
            continue;
        }
        match effect.effect_type().as_str() {
            "opacity" => {
                opacity *= effect_float(effect, "amount", source_frame, 1.0).clamp(0.0, 1.0);
            },
            "brightness" => {
                brightness += effect_float(effect, "amount", source_frame, 0.0).clamp(-1.0, 1.0);
            },
            "saturation" => {
                saturation *= effect_float(effect, "amount", source_frame, 1.0).clamp(0.0, 2.0);
            },
            "transform" => {
                transform = Transform {
                    x: effect_float(effect, "x", source_frame, 0.0).clamp(-1.0, 1.0),
                    y: effect_float(effect, "y", source_frame, 0.0).clamp(-1.0, 1.0),
                    scale: effect_float(effect, "scale", source_frame, 1.0).clamp(0.1, 4.0),
                    rotation: effect_float(effect, "rotation", source_frame, 0.0)
                        .clamp(-180.0, 180.0),
                };
            },
            _ => {},
        }
    }

    let (destination_pixels, _) = output.as_chunks_mut::<4>();
    if transform.is_identity() {
        let (source_pixels, _) = source.as_chunks::<4>();
        for (destination, source_pixel) in destination_pixels.iter_mut().zip(source_pixels) {
            blend_pixel(destination, *source_pixel, opacity, brightness, saturation);
        }
        return;
    }

    let centre_x = width as f32 / 2.0;
    let centre_y = height as f32 / 2.0;
    let translation_x = transform.x * width as f32;
    let translation_y = transform.y * height as f32;
    let radians = transform.rotation.to_radians();
    let (sin, cos) = radians.sin_cos();
    for y in 0..height {
        for x in 0..width {
            let dx = (x as f32 + 0.5 - centre_x - translation_x) / transform.scale;
            let dy = (y as f32 + 0.5 - centre_y - translation_y) / transform.scale;
            let sample_x = centre_x + dx * cos + dy * sin;
            let sample_y = centre_y - dx * sin + dy * cos;
            let Some(source_pixel) = sample_bilinear(source, width, height, sample_x, sample_y)
            else {
                continue;
            };
            blend_pixel(
                &mut destination_pixels[y * width + x],
                source_pixel,
                opacity,
                brightness,
                saturation,
            );
        }
    }
}

fn blend_pixel(
    destination: &mut [u8; 4],
    source: [u8; 4],
    opacity: f32,
    brightness: f32,
    saturation: f32,
) {
    let mut red = f32::from(source[0]);
    let mut green = f32::from(source[1]);
    let mut blue = f32::from(source[2]);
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
    let alpha = f32::from(source[3]) / 255.0 * opacity;
    if alpha <= 0.0 {
        return;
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

fn sample_bilinear(source: &[u8], width: usize, height: usize, x: f32, y: f32) -> Option<[u8; 4]> {
    if x < 0.0 || y < 0.0 || x > (width - 1) as f32 || y > (height - 1) as f32 {
        return None;
    }
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let top_left = &source[(y0 * width + x0) * 4..(y0 * width + x0) * 4 + 4];
    let top_right = &source[(y0 * width + x1) * 4..(y0 * width + x1) * 4 + 4];
    let bottom_left = &source[(y1 * width + x0) * 4..(y1 * width + x0) * 4 + 4];
    let bottom_right = &source[(y1 * width + x1) * 4..(y1 * width + x1) * 4 + 4];
    let mut output = [0_u8; 4];
    for channel in 0..4 {
        let top = f32::from(top_left[channel]) * (1.0 - fx) + f32::from(top_right[channel]) * fx;
        let bottom =
            f32::from(bottom_left[channel]) * (1.0 - fx) + f32::from(bottom_right[channel]) * fx;
        output[channel] = (top * (1.0 - fy) + bottom * fy).clamp(0.0, 255.0).round() as u8;
    }
    Some(output)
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
    use std::sync::Mutex;

    use beacon_core::{AssetId, TimeRange};
    use beacon_media::{
        AudioBlock, AudioDecoder, AudioProperties, MediaAsset, MediaInfo, MediaKind, MediaProbe,
        Thumbnail, VideoDecoder, WaveformPeaks,
    };
    use beacon_project::ProjectSettings;
    use beacon_timeline::{Clip, TrackKind, TransitionKind};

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

    fn project_with_transition() -> (Project, TrackId, ClipId, ClipId) {
        let mut project = Project::new("Transition", ProjectSettings::default()).expect("project");
        let left_asset = MediaAsset::new(
            AssetId::new(),
            "left.mp4",
            "media/left.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(100));
        let right_asset = MediaAsset::new(
            AssetId::new(),
            "right.mp4",
            "media/right.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(100));
        let left_asset_id = left_asset.id();
        let right_asset_id = right_asset.id();
        project.add_asset(left_asset).expect("left asset");
        project.add_asset(right_asset).expect("right asset");
        let track = project
            .timeline_mut()
            .add_track("Track", TrackKind::Video)
            .expect("track");
        let left = Clip::new(
            left_asset_id,
            "left",
            TimeRange::new(Frame::ZERO, Frame::new(30)),
            Frame::ZERO,
        )
        .expect("left clip");
        let right = Clip::new(
            right_asset_id,
            "right",
            TimeRange::new(Frame::new(30), Frame::new(30)),
            Frame::new(10),
        )
        .expect("right clip");
        let left_id = project.timeline_mut().add_clip(track, left).expect("left");
        let right_id = project
            .timeline_mut()
            .add_clip(track, right)
            .expect("right");
        project
            .timeline_mut()
            .add_transition(
                track,
                left_id,
                right_id,
                Frame::new(10),
                TransitionKind::CrossDissolve,
            )
            .expect("transition");
        (project, track, left_id, right_id)
    }

    fn layer(asset_id: AssetId, effects: Vec<EffectInstance>) -> VideoLayer {
        VideoLayer {
            track_id: TrackId::new(),
            clip_id: ClipId::new(),
            asset_id,
            source_frame: Frame::ZERO,
            opacity: 1.0,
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
    fn compositor_applies_transform_scale() {
        let bottom = AssetId::new();
        let top = AssetId::new();
        let source = solid_source(&[(bottom, [0, 0, 0, 255]), (top, [255, 0, 0, 255])]);
        let mut compositor = CpuCompositor::new(source);
        let output = Resolution::new(4, 4).expect("resolution");
        let request = RenderRequest {
            frame: Frame::ZERO,
            output,
            quality: PreviewQuality::Full,
            frame_rate: FrameRate::fps_30(),
        };
        let mut transform = EffectInstance::from_definition(
            &beacon_effects::builtin_effects()
                .into_iter()
                .find(|effect| effect.id.as_str() == "transform")
                .expect("transform"),
        );
        transform.set_parameter("scale", ParameterValue::Float(0.5));
        let plan = RenderPlan {
            frame: Frame::ZERO,
            video_layers: vec![layer(bottom, Vec::new()), layer(top, vec![transform])],
            audio_layers: Vec::new(),
        };
        let frame = compositor.render(&request, &plan).expect("render");
        assert_eq!(&frame.rgba()[0..4], &[0, 0, 0, 255]);
        assert_eq!(&frame.rgba()[20..24], &[255, 0, 0, 255]);
    }

    #[test]
    fn plan_blends_both_clips_during_a_transition() {
        let (project, track, left_id, right_id) = project_with_transition();
        let plan = plan_frame(&project, Frame::new(25));
        assert_eq!(plan.video_layers.len(), 2);
        let left = &plan.video_layers[0];
        let right = &plan.video_layers[1];
        assert_eq!(left.track_id, track);
        assert_eq!(left.clip_id, left_id);
        assert_eq!(right.track_id, track);
        assert_eq!(right.clip_id, right_id);
        assert!((left.opacity - 4.0 / 9.0).abs() < 1e-6);
        assert!((right.opacity - 5.0 / 9.0).abs() < 1e-6);
        assert_eq!(right.source_frame, Frame::new(5));

        assert_eq!(plan_frame(&project, Frame::new(20)).video_layers.len(), 1);
        assert_eq!(plan_frame(&project, Frame::new(29)).video_layers.len(), 1);
        let normal = plan_frame(&project, Frame::new(30));
        assert_eq!(normal.video_layers.len(), 1);
        assert_eq!(normal.video_layers[0].clip_id, right_id);
    }

    #[test]
    fn compositor_applies_layer_opacity() {
        let asset = AssetId::new();
        let source = solid_source(&[(asset, [255, 0, 0, 255])]);
        let mut compositor = CpuCompositor::new(source);
        let output = Resolution::new(1, 1).expect("resolution");
        let request = RenderRequest {
            frame: Frame::ZERO,
            output,
            quality: PreviewQuality::Full,
            frame_rate: FrameRate::fps_30(),
        };
        let mut layer = layer(asset, Vec::new());
        layer.opacity = 0.5;
        let plan = RenderPlan {
            frame: Frame::ZERO,
            video_layers: vec![layer],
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

    #[derive(Default)]
    struct StreamStats {
        opened: usize,
        seeks: usize,
        decodes: usize,
    }

    fn unused_operation() -> MediaError {
        MediaError::InvalidMedia("operation is not used by this test".to_owned())
    }

    struct FakeBackend {
        stats: Arc<Mutex<StreamStats>>,
        streaming: bool,
    }

    impl MediaProbe for FakeBackend {
        fn probe(&self, _path: &std::path::Path) -> Result<MediaInfo, MediaError> {
            Err(unused_operation())
        }
    }

    impl MediaBackend for FakeBackend {
        fn thumbnail(
            &self,
            _path: &std::path::Path,
            _at_seconds: f64,
            _max_width: u32,
        ) -> Result<Thumbnail, MediaError> {
            Err(unused_operation())
        }

        fn waveform(
            &self,
            _path: &std::path::Path,
            _buckets: usize,
        ) -> Result<WaveformPeaks, MediaError> {
            Err(unused_operation())
        }

        fn decode_frame(
            &self,
            _path: &std::path::Path,
            _at_seconds: f64,
            resolution: Resolution,
        ) -> Result<DecodedFrame, MediaError> {
            self.stats.lock().expect("stats").decodes += 1;
            DecodedFrame::new(
                Frame::ZERO,
                resolution,
                vec![0; resolution.pixel_count() as usize * 4],
            )
        }

        fn decode_audio(
            &self,
            _path: &std::path::Path,
            _start_seconds: f64,
            _duration_seconds: f64,
            _format: AudioProperties,
        ) -> Result<AudioBlock, MediaError> {
            Err(unused_operation())
        }

        fn open_video(&self, _path: &std::path::Path) -> Result<Box<dyn VideoDecoder>, MediaError> {
            Err(unused_operation())
        }

        fn open_video_stream(
            &self,
            _path: &std::path::Path,
            resolution: Resolution,
            _frame_rate: FrameRate,
            start_frame: Frame,
        ) -> Result<Box<dyn StreamingVideoDecoder>, MediaError> {
            if !self.streaming {
                return Err(MediaError::StreamingUnavailable);
            }
            self.stats.lock().expect("stats").opened += 1;
            Ok(Box::new(FakeStream {
                next: start_frame,
                resolution,
                stats: Arc::clone(&self.stats),
            }))
        }

        fn open_audio(&self, _path: &std::path::Path) -> Result<Box<dyn AudioDecoder>, MediaError> {
            Err(unused_operation())
        }
    }

    struct FakeStream {
        next: Frame,
        resolution: Resolution,
        stats: Arc<Mutex<StreamStats>>,
    }

    impl StreamingVideoDecoder for FakeStream {
        fn next_frame(&self) -> Frame {
            self.next
        }

        fn decode_next(&mut self) -> Result<DecodedFrame, MediaError> {
            self.stats.lock().expect("stats").decodes += 1;
            let frame = self.next;
            self.next = self.next.saturating_add(Frame::new(1));
            DecodedFrame::new(
                frame,
                self.resolution,
                vec![0; self.resolution.pixel_count() as usize * 4],
            )
        }

        fn seek(&mut self, frame: Frame) -> Result<(), MediaError> {
            self.stats.lock().expect("stats").seeks += 1;
            self.next = frame;
            Ok(())
        }
    }

    #[test]
    fn media_frame_source_reuses_and_seeks_streams() {
        let asset = AssetId::new();
        let clip = ClipId::new();
        let stats = Arc::new(Mutex::new(StreamStats::default()));
        let backend = Arc::new(FakeBackend {
            stats: Arc::clone(&stats),
            streaming: true,
        });
        let mut source = MediaFrameSource::new(
            backend,
            HashMap::from([(asset, PathBuf::from("media/asset.mp4"))]),
        );
        let output = Resolution::new(1, 1).expect("resolution");
        let rate = FrameRate::fps_30();
        for frame in [Frame::ZERO, Frame::new(1), Frame::new(10)] {
            let decoded = source
                .frame_for_clip(clip, asset, frame, output, rate)
                .expect("frame");
            assert_eq!(decoded.frame(), frame);
        }
        {
            let stats = stats.lock().expect("stats");
            assert_eq!(stats.opened, 1);
            assert_eq!(stats.seeks, 0);
        }
        source
            .frame_for_clip(clip, asset, Frame::new(100), output, rate)
            .expect("seeked frame");
        assert_eq!(stats.lock().expect("stats").seeks, 1);
    }

    #[test]
    fn media_frame_source_falls_back_when_streaming_is_unavailable() {
        let asset = AssetId::new();
        let clip = ClipId::new();
        let stats = Arc::new(Mutex::new(StreamStats::default()));
        let backend = Arc::new(FakeBackend {
            stats: Arc::clone(&stats),
            streaming: false,
        });
        let mut source = MediaFrameSource::new(
            backend,
            HashMap::from([(asset, PathBuf::from("media/asset.mp4"))]),
        );
        let output = Resolution::new(1, 1).expect("resolution");
        let rate = FrameRate::fps_30();
        source
            .frame_for_clip(clip, asset, Frame::ZERO, output, rate)
            .expect("first frame");
        source
            .frame_for_clip(clip, asset, Frame::new(1), output, rate)
            .expect("second frame");
        let stats = stats.lock().expect("stats");
        assert_eq!(stats.opened, 0);
        assert_eq!(stats.decodes, 2);
    }

    #[test]
    fn histogram_counts_channels_and_luma() {
        let histogram = RgbaHistogram::from_rgba(&[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ]);
        assert_eq!(histogram.red[255], 2);
        assert_eq!(histogram.red[0], 2);
        assert_eq!(histogram.green[255], 2);
        assert_eq!(histogram.blue[255], 2);
        assert_eq!(histogram.max(), 2);
        assert_eq!(histogram.luma.iter().sum::<u32>(), 4);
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
