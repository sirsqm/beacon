//! Media asset model, probing, decoding, and background job interfaces.
//!
//! This crate owns metadata about source media and defines backend-neutral
//! interfaces for probing, thumbnail generation, waveform extraction, and
//! frame/audio decoding. The default backend is an FFmpeg sidecar behind the
//! `ffmpeg-sidecar` feature; other backends can implement the same traits
//! without changing the project model.

#![forbid(unsafe_code)]

mod decode;
mod error;
#[cfg(feature = "ffmpeg-sidecar")]
mod ffmpeg;
mod media;
mod probe;
mod worker;

pub use decode::{
    AudioBlock, AudioDecoder, DecodedFrame, StreamingVideoDecoder, Thumbnail, VideoDecoder,
    WaveformPeaks,
};
pub use error::MediaError;
#[cfg(feature = "ffmpeg-sidecar")]
pub use ffmpeg::FfmpegSidecar;
pub use media::{AudioProperties, MediaAsset, MediaInfo, MediaKind, MediaLibrary};
pub use probe::{MediaBackend, MediaProbe};
pub use worker::{MediaEvent, MediaJob, MediaWorker, PreviewFrameRequest};

/// Returns the FFmpeg binary configured for this process.
///
/// `BEACON_FFMPEG` takes precedence over `PATH`, matching `FfmpegSidecar`.
#[must_use]
pub fn ffmpeg_binary() -> std::path::PathBuf {
    std::env::var_os("BEACON_FFMPEG")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("ffmpeg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_properties_validate_channels() {
        assert!(AudioProperties::new(beacon_core::SampleRate::hz_48k(), 0).is_err());
        assert!(AudioProperties::new(beacon_core::SampleRate::hz_48k(), 33).is_err());
        assert!(AudioProperties::new(beacon_core::SampleRate::hz_48k(), 2).is_ok());
    }
}
