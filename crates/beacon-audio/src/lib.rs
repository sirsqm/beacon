//! Audio buffers, gain, and mixing primitives.
//!
//! Playback, resampling, and device output are backend responsibilities. This
//! crate provides the deterministic, testable arithmetic used by those
//! backends and by export mixdown.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use beacon_core::{AssetId, Frame, FrameRate, SampleRate, TimeRange};
use beacon_effects::ParameterValue;
use beacon_media::{AudioProperties, MediaBackend, MediaError};
use beacon_project::Project;
use beacon_timeline::TrackKind;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors produced by audio primitives.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum AudioError {
    /// Channel counts must be between 1 and 32.
    #[error("audio channel count {0} is outside the supported range 1..=32")]
    InvalidChannels(u16),
    /// An interleaved sample buffer must contain whole frames.
    #[error("sample count {samples} is not a multiple of {channels} channels")]
    InvalidSampleCount {
        /// Number of samples provided.
        samples: usize,
        /// Channel count.
        channels: u16,
    },
    /// Buffers must share a format before they can be mixed.
    #[error("audio formats do not match")]
    FormatMismatch,
    /// Gain must be finite and non-negative.
    #[error("gain must be finite and non-negative")]
    InvalidGain,
}

/// The sample format of an interleaved audio buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AudioFormat {
    sample_rate: SampleRate,
    channels: u16,
}

impl AudioFormat {
    /// Creates and validates an audio format.
    pub fn new(sample_rate: SampleRate, channels: u16) -> Result<Self, AudioError> {
        if !(1..=32).contains(&channels) {
            return Err(AudioError::InvalidChannels(channels));
        }
        Ok(Self {
            sample_rate,
            channels,
        })
    }

    /// Returns the sample rate.
    #[must_use]
    pub const fn sample_rate(self) -> SampleRate {
        self.sample_rate
    }

    /// Returns the channel count.
    #[must_use]
    pub const fn channels(self) -> u16 {
        self.channels
    }
}

impl Default for AudioFormat {
    fn default() -> Self {
        Self {
            sample_rate: SampleRate::hz_48k(),
            channels: 2,
        }
    }
}

/// A linear gain multiplier.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Gain(f32);

impl Gain {
    /// Unity gain.
    pub const UNITY: Self = Self(1.0);

    /// Creates a gain multiplier. The value must be finite and non-negative.
    pub fn new(value: f32) -> Result<Self, AudioError> {
        if value.is_finite() && value >= 0.0 {
            Ok(Self(value))
        } else {
            Err(AudioError::InvalidGain)
        }
    }

    /// Creates a gain multiplier from decibels.
    pub fn from_decibels(decibels: f32) -> Result<Self, AudioError> {
        if decibels.is_finite() {
            Self::new(10.0_f32.powf(decibels / 20.0))
        } else {
            Err(AudioError::InvalidGain)
        }
    }

    /// Returns the linear multiplier.
    #[must_use]
    pub const fn linear(self) -> f32 {
        self.0
    }

    /// Returns `true` when this gain silences the signal.
    #[must_use]
    pub fn is_silent(self) -> bool {
        self.0 == 0.0
    }
}

impl Default for Gain {
    fn default() -> Self {
        Self::UNITY
    }
}

/// An interleaved floating-point audio buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBuffer {
    format: AudioFormat,
    samples: Vec<f32>,
}

impl AudioBuffer {
    /// Creates a silent buffer with the requested number of frames.
    #[must_use]
    pub fn silent(format: AudioFormat, frames: usize) -> Self {
        let samples = vec![0.0; frames.saturating_mul(usize::from(format.channels()))];
        Self { format, samples }
    }

    /// Creates a buffer from interleaved samples.
    pub fn from_samples(format: AudioFormat, samples: Vec<f32>) -> Result<Self, AudioError> {
        if !samples.len().is_multiple_of(usize::from(format.channels())) {
            return Err(AudioError::InvalidSampleCount {
                samples: samples.len(),
                channels: format.channels(),
            });
        }
        Ok(Self { format, samples })
    }

    /// Returns the buffer format.
    #[must_use]
    pub const fn format(&self) -> AudioFormat {
        self.format
    }

    /// Returns the interleaved samples.
    #[must_use]
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Returns the interleaved samples mutably.
    pub fn samples_mut(&mut self) -> &mut [f32] {
        &mut self.samples
    }

    /// Returns the number of complete frames.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.samples.len() / usize::from(self.format.channels())
    }

    /// Returns the buffer duration in seconds.
    #[must_use]
    pub fn duration_seconds(&self) -> f64 {
        self.frame_count() as f64 / f64::from(self.format.sample_rate().get())
    }

    /// Returns `true` when the buffer contains no frames.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Mixes another buffer into this one, applying gain to the source.
    ///
    /// Buffers must share a format. The shorter buffer determines how many
    /// frames are mixed; the remaining destination samples are unchanged.
    pub fn mix_from(&mut self, source: &Self, gain: Gain) -> Result<(), AudioError> {
        self.mix_from_at(0, source, gain)
    }

    /// Mixes another buffer into this one at a destination frame offset.
    ///
    /// Samples outside the destination buffer are ignored. Buffers must share
    /// a format.
    pub fn mix_from_at(
        &mut self,
        frame_offset: usize,
        source: &Self,
        gain: Gain,
    ) -> Result<(), AudioError> {
        self.mix_from_at_with_gain(frame_offset, source, gain, |_| 1.0)
    }

    /// Mixes another buffer into this one with a per-frame gain envelope.
    ///
    /// The envelope receives the zero-based source frame index. Samples outside
    /// the destination buffer are ignored. Buffers must share a format.
    pub fn mix_from_at_with_gain<F>(
        &mut self,
        frame_offset: usize,
        source: &Self,
        gain: Gain,
        envelope: F,
    ) -> Result<(), AudioError>
    where
        F: Fn(usize) -> f32,
    {
        if self.format != source.format {
            return Err(AudioError::FormatMismatch);
        }
        let channels = usize::from(self.format.channels());
        let destination_frames = self.frame_count();
        if frame_offset >= destination_frames || source.is_empty() {
            return Ok(());
        }
        let frames = source.frame_count().min(destination_frames - frame_offset);
        let destination_start = frame_offset * channels;
        let samples = frames * channels;
        let destination = &mut self.samples[destination_start..destination_start + samples];
        for (index, (destination_frame, source_frame)) in destination
            .chunks_exact_mut(channels)
            .zip(source.samples[..samples].chunks_exact(channels))
            .enumerate()
        {
            let frame_gain = gain.linear() * envelope(index);
            for (destination, sample) in destination_frame.iter_mut().zip(source_frame) {
                *destination += sample * frame_gain;
            }
        }
        Ok(())
    }

    /// Applies gain in place.
    pub fn apply_gain(&mut self, gain: Gain) {
        for sample in &mut self.samples {
            *sample *= gain.linear();
        }
    }
}

/// A source of decoded audio used by the timeline mixer.
pub trait AudioSource {
    /// Backend-specific error type.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Decodes a source-relative range at the requested output format.
    fn decode(
        &mut self,
        asset_id: AssetId,
        start_seconds: f64,
        duration_seconds: f64,
        format: AudioFormat,
    ) -> Result<AudioBuffer, Self::Error>;
}

/// A [`AudioSource`] backed by a [`MediaBackend`] and the project media paths.
pub struct MediaAudioSource {
    backend: Arc<dyn MediaBackend>,
    paths: HashMap<AssetId, PathBuf>,
}

impl MediaAudioSource {
    /// Creates an audio source for the supplied asset paths.
    #[must_use]
    pub fn new(backend: Arc<dyn MediaBackend>, paths: HashMap<AssetId, PathBuf>) -> Self {
        Self { backend, paths }
    }

    /// Replaces the asset path map after a project change.
    pub fn set_paths(&mut self, paths: HashMap<AssetId, PathBuf>) {
        self.paths = paths;
    }
}

impl AudioSource for MediaAudioSource {
    type Error = MediaError;

    fn decode(
        &mut self,
        asset_id: AssetId,
        start_seconds: f64,
        duration_seconds: f64,
        format: AudioFormat,
    ) -> Result<AudioBuffer, Self::Error> {
        let path = self
            .paths
            .get(&asset_id)
            .ok_or(MediaError::AssetNotFound(asset_id))?;
        let properties = AudioProperties::new(format.sample_rate(), format.channels())?;
        let block = self
            .backend
            .decode_audio(path, start_seconds, duration_seconds, properties)?;
        AudioBuffer::from_samples(format, block.samples().to_vec())
            .map_err(|error| MediaError::InvalidMedia(error.to_string()))
    }
}

/// Errors produced while mixing a timeline.
#[derive(Debug, Error)]
pub enum MixError<E>
where
    E: std::error::Error + Send + Sync + 'static,
{
    /// A source range could not be decoded.
    #[error("failed to decode an audio layer: {0}")]
    Source(E),
    /// A decoded buffer did not match the mix format.
    #[error("audio buffer format does not match the mix format")]
    FormatMismatch,
    /// An invalid gain was produced by an effect.
    #[error("invalid audio gain: {0}")]
    Gain(#[from] AudioError),
}

/// Returns the audio sample position of a timeline frame.
///
/// The position is rounded to the nearest sample, so a sequence of frame
/// boundaries stays monotonic even at fractional frame rates such as 29.97 fps.
#[must_use]
pub fn sample_position(frame: Frame, frame_rate: FrameRate, sample_rate: SampleRate) -> u64 {
    (frame.get() as f64 * f64::from(sample_rate.get()) / frame_rate.fps()).round() as u64
}

/// Mixes the audio tracks of a project into a single interleaved buffer.
///
/// The range is expressed in timeline frames at the project frame rate. Track
/// mute/solo state, clip enablement, and `audio-gain` effects are applied. The
/// output contains the corresponding number of audio sample frames.
pub fn mix_timeline<S>(
    project: &Project,
    format: AudioFormat,
    start_frame: Frame,
    frame_count: u64,
    source: &mut S,
) -> Result<AudioBuffer, MixError<S::Error>>
where
    S: AudioSource,
{
    let frame_rate = project.settings().frame_rate();
    let sample_rate = format.sample_rate();
    let base_sample = sample_position(start_frame, frame_rate, sample_rate);
    let total_samples = sample_position(
        start_frame.saturating_add(Frame::new(frame_count)),
        frame_rate,
        sample_rate,
    )
    .saturating_sub(base_sample) as usize;
    let mut output = AudioBuffer::silent(format, total_samples);
    if frame_count == 0 {
        return Ok(output);
    }
    let timeline_range = TimeRange::new(start_frame, Frame::new(frame_count));
    let any_solo = project.timeline().tracks().iter().any(|track| track.solo());

    for track in project.timeline().tracks() {
        if track.kind() != TrackKind::Audio || track.muted() || (any_solo && !track.solo()) {
            continue;
        }
        for clip in track.clips() {
            if !clip.enabled() {
                continue;
            }
            if let Some(overlap) = clip.range().intersection(timeline_range) {
                let fade = audio_fade_out(track, clip, frame_rate);
                mix_clip_segment(
                    &mut output,
                    clip,
                    overlap,
                    source_frame_at(clip, overlap.start()),
                    base_sample,
                    frame_rate,
                    sample_rate,
                    source,
                    fade.map(|fade| (fade, FadeDirection::Outgoing)),
                )?;
            }
            if let Some(fade) = audio_fade_in(track, clip, frame_rate)
                && let Some(overlap) = fade.window.intersection(timeline_range)
            {
                mix_clip_segment(
                    &mut output,
                    clip,
                    overlap,
                    source_frame_at(clip, overlap.start()),
                    base_sample,
                    frame_rate,
                    sample_rate,
                    source,
                    Some((fade, FadeDirection::Incoming)),
                )?;
            }
        }
    }
    Ok(output)
}

fn source_frame_at(clip: &beacon_timeline::Clip, timeline_frame: Frame) -> Frame {
    if timeline_frame >= clip.range().start() {
        clip.source_start()
            .saturating_add(timeline_frame.saturating_sub(clip.range().start()))
    } else {
        clip.source_start()
            .saturating_sub(clip.range().start().saturating_sub(timeline_frame))
    }
}

fn audio_fade_out(
    track: &beacon_timeline::Track,
    clip: &beacon_timeline::Clip,
    frame_rate: FrameRate,
) -> Option<AudioFade> {
    track.transitions().iter().find_map(|transition| {
        if !transition.kind().is_audio() {
            return None;
        }
        let (left, right) = track.transition_clips(transition)?;
        if left.id() != clip.id() || !right.enabled() {
            return None;
        }
        Some(AudioFade::new(transition.window(left, right)?, frame_rate))
    })
}

fn audio_fade_in(
    track: &beacon_timeline::Track,
    clip: &beacon_timeline::Clip,
    frame_rate: FrameRate,
) -> Option<AudioFade> {
    track.transitions().iter().find_map(|transition| {
        if !transition.kind().is_audio() {
            return None;
        }
        let (left, right) = track.transition_clips(transition)?;
        if right.id() != clip.id() || !left.enabled() {
            return None;
        }
        Some(AudioFade::new(transition.window(left, right)?, frame_rate))
    })
}

#[derive(Clone, Copy, Debug)]
enum FadeDirection {
    Outgoing,
    Incoming,
}

#[derive(Clone, Copy, Debug)]
struct AudioFade {
    window: TimeRange,
    start_seconds: f64,
    end_seconds: f64,
}

impl AudioFade {
    fn new(window: TimeRange, frame_rate: FrameRate) -> Self {
        Self {
            window,
            start_seconds: window.start().as_seconds(frame_rate),
            end_seconds: window.end().as_seconds(frame_rate),
        }
    }

    fn progress(self, sample: u64, sample_rate: SampleRate) -> f32 {
        let seconds = sample as f64 / f64::from(sample_rate.get());
        let duration = self.end_seconds - self.start_seconds;
        if duration <= f64::EPSILON {
            return 1.0;
        }
        ((seconds - self.start_seconds) / duration).clamp(0.0, 1.0) as f32
    }

    fn outgoing_gain(self, sample: u64, sample_rate: SampleRate) -> f32 {
        (self.progress(sample, sample_rate) * std::f32::consts::FRAC_PI_2).cos()
    }

    fn incoming_gain(self, sample: u64, sample_rate: SampleRate) -> f32 {
        (self.progress(sample, sample_rate) * std::f32::consts::FRAC_PI_2).sin()
    }
}

#[allow(clippy::too_many_arguments)]
fn mix_clip_segment<S>(
    output: &mut AudioBuffer,
    clip: &beacon_timeline::Clip,
    overlap: TimeRange,
    source_frame: Frame,
    base_sample: u64,
    frame_rate: FrameRate,
    sample_rate: SampleRate,
    source: &mut S,
    fade: Option<(AudioFade, FadeDirection)>,
) -> Result<(), MixError<S::Error>>
where
    S: AudioSource,
{
    let offset = sample_position(overlap.start(), frame_rate, sample_rate)
        .saturating_sub(base_sample) as usize;
    let start_seconds = source_frame.as_seconds(frame_rate);
    let duration_samples = sample_position(overlap.end(), frame_rate, sample_rate)
        .saturating_sub(sample_position(overlap.start(), frame_rate, sample_rate));
    let duration_seconds = duration_samples as f64 / f64::from(sample_rate.get());
    let decoded = source
        .decode(
            clip.asset_id(),
            start_seconds,
            duration_seconds,
            output.format(),
        )
        .map_err(MixError::Source)?;
    if decoded.format() != output.format() {
        return Err(MixError::FormatMismatch);
    }
    let gain = clip_gain(clip, source_frame)?;
    let segment_start = sample_position(overlap.start(), frame_rate, sample_rate);
    let envelope = move |index: usize| match fade {
        Some((fade, direction)) => {
            let sample = segment_start.saturating_add(index as u64);
            match direction {
                FadeDirection::Outgoing => fade.outgoing_gain(sample, sample_rate),
                FadeDirection::Incoming => fade.incoming_gain(sample, sample_rate),
            }
        },
        None => 1.0,
    };
    output
        .mix_from_at_with_gain(offset, &decoded, gain, envelope)
        .map_err(MixError::Gain)
}

fn clip_gain(clip: &beacon_timeline::Clip, source_frame: Frame) -> Result<Gain, AudioError> {
    let mut gain = 1.0_f32;
    for effect in clip.effects() {
        if !effect.enabled() || effect.effect_type().as_str() != "audio-gain" {
            continue;
        }
        let Some(ParameterValue::Float(decibels)) = effect.value_at("decibels", source_frame)
        else {
            continue;
        };
        gain *= 10.0_f32.powf(decibels as f32 / 20.0);
    }
    Gain::new(gain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo() -> AudioFormat {
        AudioFormat::new(SampleRate::hz_48k(), 2).expect("valid format")
    }

    #[test]
    fn silent_buffer_has_whole_frames() {
        let buffer = AudioBuffer::silent(stereo(), 480);
        assert_eq!(buffer.frame_count(), 480);
        assert_eq!(buffer.samples().len(), 960);
        assert!((buffer.duration_seconds() - 0.01).abs() < 1e-9);
    }

    #[test]
    fn from_samples_rejects_partial_frames() {
        let error = AudioBuffer::from_samples(stereo(), vec![0.0; 3]).expect_err("partial frame");
        assert!(matches!(
            error,
            AudioError::InvalidSampleCount {
                samples: 3,
                channels: 2
            }
        ));
    }

    #[test]
    fn mixing_applies_gain_and_overlap() {
        let format = stereo();
        let mut destination = AudioBuffer::from_samples(format, vec![0.0; 4]).expect("buffer");
        let source = AudioBuffer::from_samples(format, vec![0.5; 4]).expect("buffer");
        destination
            .mix_from(&source, Gain::new(0.5).expect("gain"))
            .expect("mix");
        assert_eq!(destination.samples(), &[0.25, 0.25, 0.25, 0.25]);
    }

    #[test]
    fn mixing_rejects_mismatched_formats() {
        let mut destination = AudioBuffer::silent(stereo(), 1);
        let mono = AudioFormat::new(SampleRate::hz_48k(), 1).expect("format");
        let source = AudioBuffer::silent(mono, 1);
        assert_eq!(
            destination.mix_from(&source, Gain::UNITY),
            Err(AudioError::FormatMismatch)
        );
    }

    struct ConstantSource {
        value: f32,
        calls: usize,
    }

    impl AudioSource for ConstantSource {
        type Error = MediaError;

        fn decode(
            &mut self,
            _asset_id: AssetId,
            _start_seconds: f64,
            duration_seconds: f64,
            format: AudioFormat,
        ) -> Result<AudioBuffer, Self::Error> {
            self.calls += 1;
            let frames = (duration_seconds * f64::from(format.sample_rate().get()))
                .round()
                .max(1.0) as usize;
            AudioBuffer::from_samples(
                format,
                vec![self.value; frames * usize::from(format.channels())],
            )
            .map_err(|error| MediaError::InvalidMedia(error.to_string()))
        }
    }

    struct AssetSource {
        values: HashMap<AssetId, f32>,
    }

    impl AudioSource for AssetSource {
        type Error = MediaError;

        fn decode(
            &mut self,
            asset_id: AssetId,
            _start_seconds: f64,
            duration_seconds: f64,
            format: AudioFormat,
        ) -> Result<AudioBuffer, Self::Error> {
            let frames = (duration_seconds * f64::from(format.sample_rate().get()))
                .round()
                .max(1.0) as usize;
            let value = self.values.get(&asset_id).copied().unwrap_or(0.0);
            AudioBuffer::from_samples(format, vec![value; frames * usize::from(format.channels())])
                .map_err(|error| MediaError::InvalidMedia(error.to_string()))
        }
    }

    fn audio_project() -> (Project, beacon_core::TrackId, beacon_core::ClipId, AssetId) {
        use beacon_media::{MediaAsset, MediaKind};
        use beacon_timeline::Clip;

        let mut project =
            Project::new("Audio", beacon_project::ProjectSettings::default()).expect("project");
        let asset = MediaAsset::new(
            AssetId::new(),
            "audio.wav",
            "media/audio.wav",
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
        let mut clip = Clip::new(
            asset_id,
            "clip",
            TimeRange::new(Frame::new(10), Frame::new(100)),
            Frame::new(20),
        )
        .expect("clip");
        let mut gain = beacon_effects::EffectInstance::from_definition(
            &beacon_effects::builtin_effects()
                .into_iter()
                .find(|effect| effect.id.as_str() == "audio-gain")
                .expect("gain"),
        );
        gain.set_parameter("decibels", ParameterValue::Float(-6.0));
        clip.add_effect(gain).expect("effect");
        let clip_id = project.timeline_mut().add_clip(track, clip).expect("clip");
        (project, track, clip_id, asset_id)
    }

    #[test]
    fn sample_positions_track_fractional_frame_rates() {
        let frame_rate = FrameRate::new(30_000, 1_001).expect("frame rate");
        let sample_rate = SampleRate::hz_48k();
        assert_eq!(sample_position(Frame::ZERO, frame_rate, sample_rate), 0);
        assert_eq!(
            sample_position(Frame::new(1), frame_rate, sample_rate),
            1_602
        );
        assert_eq!(
            sample_position(Frame::new(30), frame_rate, sample_rate),
            48_048
        );
    }

    #[test]
    fn timeline_mix_places_clips_and_applies_gain() {
        let (project, _track, clip_id, _) = audio_project();
        let mut source = ConstantSource {
            value: 0.5,
            calls: 0,
        };
        let format = AudioFormat::new(SampleRate::hz_48k(), 2).expect("format");
        let mixed = mix_timeline(&project, format, Frame::new(0), 30, &mut source).expect("mix");
        assert_eq!(source.calls, 1);
        assert_eq!(mixed.frame_count(), 48_000);
        assert_eq!(&mixed.samples()[..32_000], &vec![0.0; 32_000]);
        let expected = 0.5 * 10.0_f32.powf(-6.0 / 20.0);
        assert!(
            mixed.samples()[32_000..]
                .iter()
                .all(|sample| (*sample - expected).abs() < 1e-6)
        );
        assert_eq!(
            project
                .timeline()
                .find_clip(clip_id)
                .expect("clip")
                .1
                .effects()
                .len(),
            1
        );
    }

    #[test]
    fn audio_transition_crossfades_with_constant_power() {
        use beacon_media::{MediaAsset, MediaKind};
        use beacon_timeline::{Clip, TransitionKind};

        let mut project =
            Project::new("Crossfade", beacon_project::ProjectSettings::default()).expect("project");
        let left_asset = MediaAsset::new(
            AssetId::new(),
            "left.wav",
            "media/left.wav",
            MediaKind::Audio,
        )
        .expect("asset")
        .with_duration(Frame::new(100));
        let right_asset = MediaAsset::new(
            AssetId::new(),
            "right.wav",
            "media/right.wav",
            MediaKind::Audio,
        )
        .expect("asset")
        .with_duration(Frame::new(100));
        let left_asset_id = left_asset.id();
        let right_asset_id = right_asset.id();
        project.add_asset(left_asset).expect("left asset");
        project.add_asset(right_asset).expect("right asset");
        let track = project
            .timeline_mut()
            .add_track("Audio 1", TrackKind::Audio)
            .expect("track");
        let left_id = project
            .timeline_mut()
            .add_clip(
                track,
                Clip::new(
                    left_asset_id,
                    "left",
                    TimeRange::new(Frame::ZERO, Frame::new(30)),
                    Frame::ZERO,
                )
                .expect("left clip"),
            )
            .expect("add left");
        let right_id = project
            .timeline_mut()
            .add_clip(
                track,
                Clip::new(
                    right_asset_id,
                    "right",
                    TimeRange::new(Frame::new(30), Frame::new(30)),
                    Frame::new(10),
                )
                .expect("right clip"),
            )
            .expect("add right");
        project
            .timeline_mut()
            .add_transition(
                track,
                left_id,
                right_id,
                Frame::new(10),
                TransitionKind::AudioCrossfade,
            )
            .expect("transition");

        let mut source = AssetSource {
            values: HashMap::from([(left_asset_id, 0.8), (right_asset_id, 0.2)]),
        };
        let format = AudioFormat::new(SampleRate::hz_48k(), 1).expect("format");
        let mixed = mix_timeline(&project, format, Frame::ZERO, 60, &mut source).expect("mix");
        let sample_at = |frame: u64| {
            sample_position(Frame::new(frame), FrameRate::fps_30(), SampleRate::hz_48k()) as usize
        };
        assert!((mixed.samples()[sample_at(19)] - 0.8).abs() < 1e-6);
        assert!((mixed.samples()[sample_at(20)] - 0.8).abs() < 1e-6);
        assert!((mixed.samples()[sample_at(25)] - 0.707_106_77).abs() < 1e-5);
        assert!((mixed.samples()[sample_at(30) - 1] - 0.2).abs() < 1e-4);
        assert!((mixed.samples()[sample_at(30)] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn muted_and_non_solo_tracks_are_skipped() {
        let (mut project, track, _, _) = audio_project();
        let mut source = ConstantSource {
            value: 1.0,
            calls: 0,
        };
        let format = AudioFormat::new(SampleRate::hz_48k(), 1).expect("format");
        project
            .timeline_mut()
            .set_track_muted(track, true)
            .expect("mute");
        let mixed = mix_timeline(&project, format, Frame::new(10), 5, &mut source).expect("mix");
        assert_eq!(source.calls, 0);
        assert!(mixed.samples().iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn gain_validates_values() {
        assert!(Gain::new(-1.0).is_err());
        assert!(Gain::new(f32::NAN).is_err());
        assert!(Gain::new(2.0).is_ok());
        let gain = Gain::from_decibels(-6.0).expect("gain");
        assert!((gain.linear() - 0.501_187).abs() < 1e-5);
    }
}
