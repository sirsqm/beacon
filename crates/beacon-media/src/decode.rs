//! Backend-neutral decoded media data and decoder traits.

use beacon_core::{Frame, FrameRate, Resolution, TimeRange};

use crate::{AudioProperties, MediaError};

/// A decoded RGBA frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedFrame {
    frame: Frame,
    resolution: Resolution,
    rgba: Vec<u8>,
}

impl DecodedFrame {
    /// Creates a decoded frame and validates the buffer length.
    pub fn new(frame: Frame, resolution: Resolution, rgba: Vec<u8>) -> Result<Self, MediaError> {
        validate_rgba(resolution, &rgba)?;
        Ok(Self {
            frame,
            resolution,
            rgba,
        })
    }

    /// Returns the source frame number.
    #[must_use]
    pub const fn frame(&self) -> Frame {
        self.frame
    }

    /// Returns the frame resolution.
    #[must_use]
    pub const fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// Returns the RGBA8 pixel data.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Consumes the frame and returns its RGBA8 pixel data.
    #[must_use]
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }
}

/// A decoded thumbnail image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    resolution: Resolution,
    rgba: Vec<u8>,
}

impl Thumbnail {
    /// Creates a thumbnail and validates the buffer length.
    pub fn new(resolution: Resolution, rgba: Vec<u8>) -> Result<Self, MediaError> {
        validate_rgba(resolution, &rgba)?;
        Ok(Self { resolution, rgba })
    }

    /// Returns the thumbnail resolution.
    #[must_use]
    pub const fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// Returns the RGBA8 pixel data.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// A block of interleaved audio samples.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBlock {
    properties: AudioProperties,
    samples: Vec<f32>,
}

impl AudioBlock {
    /// Creates an audio block and validates frame alignment.
    pub fn new(properties: AudioProperties, samples: Vec<f32>) -> Result<Self, MediaError> {
        let channels = usize::from(properties.channels());
        if !samples.len().is_multiple_of(channels) {
            return Err(MediaError::InvalidMedia(format!(
                "sample count {} is not a multiple of {channels} channels",
                samples.len()
            )));
        }
        Ok(Self {
            properties,
            samples,
        })
    }

    /// Returns the audio properties.
    #[must_use]
    pub const fn properties(&self) -> AudioProperties {
        self.properties
    }

    /// Returns the interleaved samples.
    #[must_use]
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
}

/// Normalized waveform peaks.
#[derive(Clone, Debug, PartialEq)]
pub struct WaveformPeaks {
    peaks: Vec<f32>,
    duration_seconds: Option<f64>,
}

impl WaveformPeaks {
    /// Creates waveform peaks. Every value must be finite and within `0..=1`.
    pub fn new(peaks: Vec<f32>, duration_seconds: Option<f64>) -> Result<Self, MediaError> {
        if peaks
            .iter()
            .any(|peak| !peak.is_finite() || !(0.0..=1.0).contains(peak))
        {
            return Err(MediaError::InvalidMedia(
                "waveform peaks must be finite and within 0..=1".to_owned(),
            ));
        }
        Ok(Self {
            peaks,
            duration_seconds,
        })
    }

    /// Returns the normalized peaks.
    #[must_use]
    pub fn peaks(&self) -> &[f32] {
        &self.peaks
    }

    /// Returns the source duration in seconds, when known.
    #[must_use]
    pub const fn duration_seconds(&self) -> Option<f64> {
        self.duration_seconds
    }
}

/// A backend capable of decoding video frames.
pub trait VideoDecoder: Send {
    /// Returns the source frame rate.
    fn frame_rate(&self) -> FrameRate;

    /// Returns the decoded frame resolution.
    fn resolution(&self) -> Resolution;

    /// Decodes one source frame.
    fn decode_frame(&mut self, frame: Frame) -> Result<DecodedFrame, MediaError>;
}

/// A sequential video decoder that keeps a source stream open.
///
/// Callers request frames in display order. Seeking restarts the stream at the
/// requested frame. Implementations may decode ahead internally, but must return
/// frames in the order reported by [`Self::next_frame`].
pub trait StreamingVideoDecoder: Send {
    /// Returns the next frame that [`Self::decode_next`] will produce.
    fn next_frame(&self) -> Frame;

    /// Decodes the next frame in display order.
    fn decode_next(&mut self) -> Result<DecodedFrame, MediaError>;

    /// Restarts the stream at a frame.
    fn seek(&mut self, frame: Frame) -> Result<(), MediaError>;
}

/// A backend capable of decoding audio.
pub trait AudioDecoder: Send {
    /// Returns the decoded audio properties.
    fn properties(&self) -> AudioProperties;

    /// Decodes a timeline range using the project frame rate.
    fn decode_range(
        &mut self,
        range: TimeRange,
        timeline_frame_rate: FrameRate,
    ) -> Result<AudioBlock, MediaError>;
}

fn validate_rgba(resolution: Resolution, rgba: &[u8]) -> Result<(), MediaError> {
    let expected = resolution
        .pixel_count()
        .checked_mul(4)
        .ok_or_else(|| MediaError::InvalidMedia("RGBA buffer size overflow".to_owned()))?;
    if rgba.len() as u64 != expected {
        return Err(MediaError::InvalidMedia(format!(
            "expected {expected} RGBA bytes for {}x{}, got {}",
            resolution.width(),
            resolution.height(),
            rgba.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_frames_validate_buffer_length() {
        let resolution = Resolution::new(2, 2).expect("resolution");
        assert!(DecodedFrame::new(Frame::ZERO, resolution, vec![0; 16]).is_ok());
        assert!(DecodedFrame::new(Frame::ZERO, resolution, vec![0; 15]).is_err());
    }

    #[test]
    fn audio_blocks_require_whole_frames() {
        let properties = AudioProperties::new(beacon_core::SampleRate::hz_48k(), 2).expect("audio");
        assert!(AudioBlock::new(properties, vec![0.0; 8]).is_ok());
        assert!(AudioBlock::new(properties, vec![0.0; 7]).is_err());
    }

    #[test]
    fn waveform_peaks_are_validated() {
        assert!(WaveformPeaks::new(vec![0.0, 0.5, 1.0], Some(1.0)).is_ok());
        assert!(WaveformPeaks::new(vec![1.2], None).is_err());
        assert!(WaveformPeaks::new(vec![f32::NAN], None).is_err());
    }
}
