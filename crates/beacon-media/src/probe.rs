//! Probing and backend traits.

use std::path::Path;

use crate::{AudioDecoder, MediaError, MediaInfo, Thumbnail, VideoDecoder, WaveformPeaks};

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

    /// Opens a video decoder for the file.
    fn open_video(&self, path: &Path) -> Result<Box<dyn VideoDecoder>, MediaError>;

    /// Opens an audio decoder for the file.
    fn open_audio(&self, path: &Path) -> Result<Box<dyn AudioDecoder>, MediaError>;
}
