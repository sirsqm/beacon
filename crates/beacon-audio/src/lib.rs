//! Audio buffers, gain, and mixing primitives.
//!
//! Playback, resampling, and device output are backend responsibilities. This
//! crate provides the deterministic, testable arithmetic used by those
//! backends and by export mixdown.

#![forbid(unsafe_code)]

use beacon_core::SampleRate;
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
        if self.format != source.format {
            return Err(AudioError::FormatMismatch);
        }
        let samples = self.samples.len().min(source.samples.len());
        for (destination, sample) in self.samples[..samples]
            .iter_mut()
            .zip(&source.samples[..samples])
        {
            *destination += sample * gain.linear();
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

    #[test]
    fn gain_validates_values() {
        assert!(Gain::new(-1.0).is_err());
        assert!(Gain::new(f32::NAN).is_err());
        assert!(Gain::new(2.0).is_ok());
        let gain = Gain::from_decibels(-6.0).expect("gain");
        assert!((gain.linear() - 0.501_187).abs() < 1e-5);
    }
}
