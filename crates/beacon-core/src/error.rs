//! Core error types.

use thiserror::Error;

use crate::time::Frame;

/// Errors produced by foundational Beacon types.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// A frame rate must have non-zero numerator and denominator.
    #[error("frame rate must have non-zero numerator and denominator")]
    InvalidFrameRate,
    /// A frame rate is outside the range supported by the editor.
    #[error("frame rate {numerator}/{denominator} is outside the supported range")]
    FrameRateOutOfRange {
        /// Frame rate numerator.
        numerator: u32,
        /// Frame rate denominator.
        denominator: u32,
    },
    /// A resolution must have non-zero width and height.
    #[error("resolution must have non-zero width and height")]
    InvalidResolution,
    /// A range end precedes its start.
    #[error("range end {end:?} precedes start {start:?}")]
    InvalidRange {
        /// Inclusive start frame.
        start: Frame,
        /// Exclusive end frame.
        end: Frame,
    },
    /// A sample rate is outside the supported range.
    #[error("sample rate {0} Hz is outside the supported range 8000..=192000 Hz")]
    InvalidSampleRate(u32),
}

/// Convenience result type for core operations.
pub type Result<T> = std::result::Result<T, CoreError>;
