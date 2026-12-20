//! Probing and backend traits.

use std::path::Path;

use beacon_core::{Frame, FrameRate, Resolution};

use crate::{
    AudioBlock, AudioDecoder, AudioProperties, DecodedFrame, MediaError, MediaInfo,
    StreamingVideoDecoder, Thumbnail, VideoDecoder, WaveformPeaks,
};

/// A backend capable of inspecting media files.
pub trait MediaProbe {
    /// Inspects a media file and returns its metadata.
    fn probe(&self, path: &Path) -> Result<MediaInfo, MediaError>;
}

/// A complete media backend used by import, thumbnail, waveform, and decode
/// workflows.
pub trait MediaBackend: MediaProbe + Send + Sync {
    /// Decodes a representative frame as a thumbnail.
    fn thumbnail(
        &self,
        path: &Path,
        at_seconds: f64,
        max_width: u32,
    ) -> Result<Thumbnail, MediaError>;

    /// Extracts normalized waveform peaks.
    fn waveform(&self, path: &Path, buckets: usize) -> Result<WaveformPeaks, MediaError>;

    /// Decodes one frame at a requested output resolution.
    ///
    /// Unlike [`Self::open_video`], this method may let the backend scale during
    /// decode, which avoids a full-resolution CPU copy for previews and exports.
    fn decode_frame(
        &self,
        path: &Path,
        at_seconds: f64,
        resolution: Resolution,
    ) -> Result<DecodedFrame, MediaError>;

    /// Decodes an audio range into a target sample rate and channel count.
    fn decode_audio(
        &self,
        path: &Path,
        start_seconds: f64,
        duration_seconds: f64,
        format: AudioProperties,
    ) -> Result<AudioBlock, MediaError>;

    /// Opens a video decoder for the file.
    fn open_video(&self, path: &Path) -> Result<Box<dyn VideoDecoder>, MediaError>;

    /// Opens a sequential video stream at a requested frame.
    ///
    /// Backends that cannot keep a stream open may leave the default
    /// implementation, which reports [`MediaError::StreamingUnavailable`].
    fn open_video_stream(
        &self,
        _path: &Path,
        _resolution: Resolution,
        _frame_rate: FrameRate,
        _start_frame: Frame,
    ) -> Result<Box<dyn StreamingVideoDecoder>, MediaError> {
        Err(MediaError::StreamingUnavailable)
    }

    /// Opens an audio decoder for the file.
    fn open_audio(&self, path: &Path) -> Result<Box<dyn AudioDecoder>, MediaError>;
}
