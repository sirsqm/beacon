//! Frame-accurate time, frame rates, ranges, and resolutions.
//!
//! Beacon uses integer frame counts for editing decisions. Seconds are only
//! used at boundaries such as playback timing and export configuration.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// A frame count.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Frame(u64);

impl Frame {
    /// The zero frame.
    pub const ZERO: Self = Self(0);

    /// Creates a frame count.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the raw frame count.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Returns `true` when this is the zero frame.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Adds two frame counts, saturating at [`u64::MAX`].
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    /// Subtracts a frame count, saturating at zero.
    #[must_use]
    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// Converts seconds to the nearest frame at the given rate.
    #[must_use]
    pub fn from_seconds(seconds: f64, rate: FrameRate) -> Self {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Self::ZERO;
        }
        let frames = (seconds * rate.fps()).round();
        if frames >= u64::MAX as f64 {
            Self(u64::MAX)
        } else {
            Self(frames as u64)
        }
    }

    /// Converts this frame to seconds at the given rate.
    #[must_use]
    pub fn as_seconds(self, rate: FrameRate) -> f64 {
        self.0 as f64 / rate.fps()
    }
}

impl fmt::Display for Frame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A rational frame rate, such as 30/1 or 30000/1001.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameRate {
    numerator: u32,
    denominator: u32,
}

impl FrameRate {
    /// Smallest supported frame rate, in frames per second.
    pub const MIN_FPS: f64 = 1.0;
    /// Largest supported frame rate, in frames per second.
    pub const MAX_FPS: f64 = 1_000.0;

    /// Creates and validates a frame rate.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self> {
        if numerator == 0 || denominator == 0 {
            return Err(CoreError::InvalidFrameRate);
        }
        let fps = f64::from(numerator) / f64::from(denominator);
        if !(Self::MIN_FPS..=Self::MAX_FPS).contains(&fps) {
            return Err(CoreError::FrameRateOutOfRange {
                numerator,
                denominator,
            });
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    /// Returns the numerator.
    #[must_use]
    pub const fn numerator(self) -> u32 {
        self.numerator
    }

    /// Returns the denominator.
    #[must_use]
    pub const fn denominator(self) -> u32 {
        self.denominator
    }

    /// Returns the rate in frames per second.
    #[must_use]
    pub fn fps(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }

    /// Returns the nominal integer rate used for non-drop timecode.
    #[must_use]
    pub fn nominal_fps(self) -> u64 {
        self.fps().round().max(1.0) as u64
    }

    /// Formats a frame as non-drop-frame timecode (`HH:MM:SS:FF`).
    #[must_use]
    pub fn timecode(self, frame: Frame) -> Timecode {
        let nominal = self.nominal_fps();
        let total_seconds = frame.get() / nominal;
        let frames = frame.get() % nominal;
        Timecode {
            hours: total_seconds / 3_600,
            minutes: (total_seconds % 3_600) / 60,
            seconds: total_seconds % 60,
            frames,
        }
    }

    /// 23.976 fps (24000/1001).
    #[must_use]
    pub const fn fps_23_976() -> Self {
        Self {
            numerator: 24_000,
            denominator: 1_001,
        }
    }

    /// 24 fps.
    #[must_use]
    pub const fn fps_24() -> Self {
        Self {
            numerator: 24,
            denominator: 1,
        }
    }

    /// 25 fps.
    #[must_use]
    pub const fn fps_25() -> Self {
        Self {
            numerator: 25,
            denominator: 1,
        }
    }

    /// 29.97 fps (30000/1001).
    #[must_use]
    pub const fn fps_29_97() -> Self {
        Self {
            numerator: 30_000,
            denominator: 1_001,
        }
    }

    /// 30 fps.
    #[must_use]
    pub const fn fps_30() -> Self {
        Self {
            numerator: 30,
            denominator: 1,
        }
    }

    /// 50 fps.
    #[must_use]
    pub const fn fps_50() -> Self {
        Self {
            numerator: 50,
            denominator: 1,
        }
    }

    /// 59.94 fps (60000/1001).
    #[must_use]
    pub const fn fps_59_94() -> Self {
        Self {
            numerator: 60_000,
            denominator: 1_001,
        }
    }

    /// 60 fps.
    #[must_use]
    pub const fn fps_60() -> Self {
        Self {
            numerator: 60,
            denominator: 1,
        }
    }
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::fps_30()
    }
}

/// A non-drop-frame timecode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Timecode {
    /// Hours component.
    pub hours: u64,
    /// Minutes component.
    pub minutes: u64,
    /// Seconds component.
    pub seconds: u64,
    /// Frames component.
    pub frames: u64,
}

impl fmt::Display for Timecode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:02}:{:02}:{:02}:{:02}",
            self.hours, self.minutes, self.seconds, self.frames
        )
    }
}

/// A half-open range of frames on a timeline or in a source asset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeRange {
    start: Frame,
    duration: Frame,
}

impl TimeRange {
    /// Creates a range. Zero-length ranges are permitted by this type; editing
    /// operations reject them where a non-empty clip is required.
    #[must_use]
    pub const fn new(start: Frame, duration: Frame) -> Self {
        Self { start, duration }
    }

    /// Creates a range from inclusive start and exclusive end frames.
    pub fn from_bounds(start: Frame, end: Frame) -> Result<Self> {
        if end < start {
            return Err(CoreError::InvalidRange { start, end });
        }
        Ok(Self {
            start,
            duration: Frame::new(end.get() - start.get()),
        })
    }

    /// Returns the inclusive start frame.
    #[must_use]
    pub const fn start(self) -> Frame {
        self.start
    }

    /// Returns the exclusive end frame.
    #[must_use]
    pub const fn end(self) -> Frame {
        Frame::new(self.start.get().saturating_add(self.duration.get()))
    }

    /// Returns the duration in frames.
    #[must_use]
    pub const fn duration(self) -> Frame {
        self.duration
    }

    /// Returns `true` when the range has no frames.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.duration.is_zero()
    }

    /// Returns `true` when the frame lies inside the half-open range.
    #[must_use]
    pub const fn contains(self, frame: Frame) -> bool {
        frame.get() >= self.start.get() && frame.get() < self.end().get()
    }

    /// Returns `true` when two non-empty ranges overlap.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.start.get() < other.end().get()
            && other.start.get() < self.end().get()
    }

    /// Returns the overlapping range, if any.
    #[must_use]
    pub fn intersection(self, other: Self) -> Option<Self> {
        if !self.overlaps(other) {
            return None;
        }
        let start = Frame::new(self.start.get().max(other.start.get()));
        let end = Frame::new(self.end().get().min(other.end().get()));
        Self::from_bounds(start, end).ok()
    }
}

/// A raster resolution in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Resolution {
    width: u32,
    height: u32,
}

impl Resolution {
    /// Creates and validates a resolution.
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidResolution);
        }
        Ok(Self { width, height })
    }

    /// Returns the width in pixels.
    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    /// Returns the height in pixels.
    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }

    /// Returns the total pixel count.
    #[must_use]
    pub const fn pixel_count(self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Returns the aspect ratio as width divided by height.
    #[must_use]
    pub fn aspect_ratio(self) -> f64 {
        f64::from(self.width) / f64::from(self.height)
    }

    /// 1920x1080.
    #[must_use]
    pub const fn hd_1080p() -> Self {
        Self {
            width: 1_920,
            height: 1_080,
        }
    }

    /// 3840x2160.
    #[must_use]
    pub const fn uhd_4k() -> Self {
        Self {
            width: 3_840,
            height: 2_160,
        }
    }
}

impl Default for Resolution {
    fn default() -> Self {
        Self::hd_1080p()
    }
}

/// An audio sample rate in hertz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SampleRate(u32);

impl SampleRate {
    /// Lowest supported sample rate.
    pub const MIN_HZ: u32 = 8_000;
    /// Highest supported sample rate.
    pub const MAX_HZ: u32 = 192_000;

    /// Creates and validates a sample rate.
    pub fn new(hertz: u32) -> Result<Self> {
        if !(Self::MIN_HZ..=Self::MAX_HZ).contains(&hertz) {
            return Err(CoreError::InvalidSampleRate(hertz));
        }
        Ok(Self(hertz))
    }

    /// Returns the rate in hertz.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// 48 kHz, the default project sample rate.
    #[must_use]
    pub const fn hz_48k() -> Self {
        Self(48_000)
    }
}

impl Default for SampleRate {
    fn default() -> Self {
        Self::hz_48k()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rate_rejects_invalid_values() {
        assert_eq!(FrameRate::new(0, 1), Err(CoreError::InvalidFrameRate));
        assert_eq!(FrameRate::new(1, 0), Err(CoreError::InvalidFrameRate));
        assert!(matches!(
            FrameRate::new(1, 1_000),
            Err(CoreError::FrameRateOutOfRange { .. })
        ));
    }

    #[test]
    fn timecode_uses_nominal_rate() {
        let rate = FrameRate::fps_29_97();
        let frame = Frame::new(30 * 60 + 5);
        assert_eq!(rate.timecode(frame).to_string(), "00:01:00:05");
    }

    #[test]
    fn ranges_are_half_open() {
        let range = TimeRange::new(Frame::new(10), Frame::new(5));
        assert_eq!(range.end(), Frame::new(15));
        assert!(range.contains(Frame::new(10)));
        assert!(range.contains(Frame::new(14)));
        assert!(!range.contains(Frame::new(15)));
        assert!(!range.is_empty());
    }

    #[test]
    fn adjacent_ranges_do_not_overlap() {
        let first = TimeRange::new(Frame::new(0), Frame::new(10));
        let second = TimeRange::new(Frame::new(10), Frame::new(10));
        assert!(!first.overlaps(second));
        assert_eq!(first.intersection(second), None);
    }

    #[test]
    fn overlapping_ranges_have_intersection() {
        let first = TimeRange::new(Frame::new(0), Frame::new(10));
        let second = TimeRange::new(Frame::new(5), Frame::new(10));
        let intersection = first.intersection(second).expect("intersection");
        assert_eq!(intersection, TimeRange::new(Frame::new(5), Frame::new(5)));
    }

    #[test]
    fn seconds_round_trip_at_frame_boundaries() {
        let rate = FrameRate::fps_25();
        let frame = Frame::new(75);
        assert!((frame.as_seconds(rate) - 3.0).abs() < f64::EPSILON);
        assert_eq!(Frame::from_seconds(3.0, rate), frame);
    }

    #[test]
    fn resolution_and_sample_rate_validate() {
        assert_eq!(Resolution::new(0, 1080), Err(CoreError::InvalidResolution));
        assert_eq!(SampleRate::new(1), Err(CoreError::InvalidSampleRate(1)));
        assert_eq!(SampleRate::new(48_000), Ok(SampleRate::hz_48k()));
    }
}
