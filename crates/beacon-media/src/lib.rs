//! Media asset model and probing interfaces.
//!
//! This crate owns metadata about source media. Decoding and encoding backends
//! are intentionally kept behind traits so Beacon can adopt FFmpeg, platform
//! codecs, or pure-Rust decoders without changing the project model.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use beacon_core::{AssetId, Frame, Resolution, SampleRate};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors produced by media operations.
#[derive(Debug, Error)]
pub enum MediaError {
    /// A filesystem operation failed.
    #[error("failed to access {path}: {source}")]
    Io {
        /// Path that could not be accessed.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// An asset with the same identifier is already in the library.
    #[error("media asset {0} is already in the library")]
    DuplicateAsset(AssetId),
    /// No asset with this identifier exists.
    #[error("media asset {0} was not found")]
    AssetNotFound(AssetId),
    /// A media asset must have a non-empty name.
    #[error("media asset name must not be empty")]
    InvalidName,
    /// Channel counts must be between 1 and 32.
    #[error("audio channel count {0} is outside the supported range 1..=32")]
    InvalidChannels(u16),
    /// A probing backend could not read the media.
    #[error("failed to probe media: {0}")]
    Probe(String),
}

/// The broad category of a media asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// A video file that may also contain audio.
    Video,
    /// An audio-only file.
    Audio,
    /// A still image.
    Image,
    /// A file whose type is not yet known.
    Other,
}

impl MediaKind {
    /// Returns a short human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Image => "Image",
            Self::Other => "Other",
        }
    }

    /// Returns `true` when the asset contributes a visual layer.
    #[must_use]
    pub const fn is_visual(self) -> bool {
        matches!(self, Self::Video | Self::Image)
    }

    /// Returns `true` when the asset contributes audio.
    #[must_use]
    pub const fn has_audio(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }
}

/// Audio stream properties discovered while probing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioProperties {
    sample_rate: SampleRate,
    channels: u16,
}

impl AudioProperties {
    /// Creates and validates audio properties.
    pub fn new(sample_rate: SampleRate, channels: u16) -> Result<Self, MediaError> {
        if !(1..=32).contains(&channels) {
            return Err(MediaError::InvalidChannels(channels));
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

/// Metadata for a media asset in the project library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaAsset {
    id: AssetId,
    name: String,
    path: PathBuf,
    kind: MediaKind,
    duration: Option<Frame>,
    resolution: Option<Resolution>,
    audio: Option<AudioProperties>,
}

impl MediaAsset {
    /// Creates an asset. Duration and stream details can be added with the
    /// builder methods once a probing backend has inspected the file.
    pub fn new(
        id: AssetId,
        name: impl Into<String>,
        path: impl Into<PathBuf>,
        kind: MediaKind,
    ) -> Result<Self, MediaError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(MediaError::InvalidName);
        }
        Ok(Self {
            id,
            name,
            path: path.into(),
            kind,
            duration: None,
            resolution: None,
            audio: None,
        })
    }

    /// Sets the asset duration.
    #[must_use]
    pub fn with_duration(mut self, duration: Frame) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Sets the asset resolution.
    #[must_use]
    pub fn with_resolution(mut self, resolution: Resolution) -> Self {
        self.resolution = Some(resolution);
        self
    }

    /// Sets the asset audio properties.
    #[must_use]
    pub fn with_audio(mut self, audio: AudioProperties) -> Self {
        self.audio = Some(audio);
        self
    }

    /// Returns the asset identifier.
    #[must_use]
    pub const fn id(&self) -> AssetId {
        self.id
    }

    /// Returns the display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the source path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the media kind.
    #[must_use]
    pub const fn kind(&self) -> MediaKind {
        self.kind
    }

    /// Returns the duration, when known.
    #[must_use]
    pub const fn duration(&self) -> Option<Frame> {
        self.duration
    }

    /// Returns the resolution, when known.
    #[must_use]
    pub const fn resolution(&self) -> Option<Resolution> {
        self.resolution
    }

    /// Returns the audio properties, when known.
    #[must_use]
    pub const fn audio(&self) -> Option<AudioProperties> {
        self.audio
    }
}

/// Metadata returned by a probing backend.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// Broad media category.
    pub kind: MediaKind,
    /// Duration, when known.
    pub duration: Option<Frame>,
    /// Visual resolution, when known.
    pub resolution: Option<Resolution>,
    /// Audio properties, when known.
    pub audio: Option<AudioProperties>,
}

/// A backend capable of inspecting media files.
pub trait MediaProbe {
    /// Inspects a media file and returns its metadata.
    fn probe(&self, path: &Path) -> Result<MediaInfo, MediaError>;
}

/// A collection of media assets belonging to a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaLibrary {
    assets: Vec<MediaAsset>,
}

impl MediaLibrary {
    /// Creates an empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an asset, rejecting duplicate identifiers.
    pub fn add(&mut self, asset: MediaAsset) -> Result<(), MediaError> {
        if self.get(asset.id()).is_some() {
            return Err(MediaError::DuplicateAsset(asset.id()));
        }
        self.assets.push(asset);
        Ok(())
    }

    /// Removes an asset by identifier.
    pub fn remove(&mut self, id: AssetId) -> Result<MediaAsset, MediaError> {
        let index = self
            .assets
            .iter()
            .position(|asset| asset.id() == id)
            .ok_or(MediaError::AssetNotFound(id))?;
        Ok(self.assets.remove(index))
    }

    /// Returns an asset by identifier.
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&MediaAsset> {
        self.assets.iter().find(|asset| asset.id() == id)
    }

    /// Iterates over assets in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &MediaAsset> {
        self.assets.iter()
    }

    /// Returns the number of assets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Returns `true` when the library is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> MediaAsset {
        MediaAsset::new(
            AssetId::new(),
            name,
            format!("media/{name}.mp4"),
            MediaKind::Video,
        )
        .expect("valid asset")
    }

    #[test]
    fn library_rejects_duplicate_ids() {
        let mut library = MediaLibrary::new();
        let asset = asset("first");
        let id = asset.id();
        library.add(asset).expect("add asset");
        let duplicate = MediaAsset::new(id, "duplicate", "media/duplicate.mp4", MediaKind::Video)
            .expect("valid asset");
        assert!(matches!(
            library.add(duplicate),
            Err(MediaError::DuplicateAsset(duplicate_id)) if duplicate_id == id
        ));
    }

    #[test]
    fn library_removes_assets() {
        let mut library = MediaLibrary::new();
        let asset = asset("clip");
        let id = asset.id();
        library.add(asset).expect("add asset");
        assert_eq!(library.remove(id).expect("remove asset").name(), "clip");
        assert!(matches!(
            library.remove(id),
            Err(MediaError::AssetNotFound(missing)) if missing == id
        ));
    }

    #[test]
    fn audio_properties_validate_channels() {
        assert!(AudioProperties::new(SampleRate::hz_48k(), 0).is_err());
        assert!(AudioProperties::new(SampleRate::hz_48k(), 33).is_err());
        assert!(AudioProperties::new(SampleRate::hz_48k(), 2).is_ok());
    }

    #[test]
    fn empty_names_are_rejected() {
        let error = MediaAsset::new(AssetId::new(), "  ", "media/file.mp4", MediaKind::Video)
            .expect_err("empty name");
        assert!(matches!(error, MediaError::InvalidName));
    }
}
