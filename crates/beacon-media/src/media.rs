//! Media asset metadata and library storage.

use std::path::{Path, PathBuf};

use beacon_core::{AssetId, Frame, FrameRate, Resolution, SampleRate};
use serde::{Deserialize, Serialize};

use crate::MediaError;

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
    #[serde(default)]
    source_frame_rate: Option<FrameRate>,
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
            source_frame_rate: None,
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

    /// Sets the source frame rate reported by the probing backend.
    #[must_use]
    pub fn with_source_frame_rate(mut self, frame_rate: FrameRate) -> Self {
        self.source_frame_rate = Some(frame_rate);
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

    /// Replaces the source path.
    pub fn set_path(&mut self, path: impl Into<PathBuf>) {
        self.path = path.into();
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

    /// Returns the source frame rate, when known.
    #[must_use]
    pub const fn source_frame_rate(&self) -> Option<FrameRate> {
        self.source_frame_rate
    }
}

/// Metadata returned by a probing backend.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaInfo {
    /// Broad media category.
    pub kind: MediaKind,
    /// Duration expressed in source frames, when a frame rate is known.
    pub duration: Option<Frame>,
    /// Duration in seconds, when known.
    pub duration_seconds: Option<f64>,
    /// Source frame rate, when the file has a video stream.
    pub frame_rate: Option<FrameRate>,
    /// Visual resolution, when known.
    pub resolution: Option<Resolution>,
    /// Audio properties, when known.
    pub audio: Option<AudioProperties>,
    /// Video codec name reported by the backend.
    pub video_codec: Option<String>,
    /// Audio codec name reported by the backend.
    pub audio_codec: Option<String>,
}

impl MediaInfo {
    /// Converts probed metadata into a project asset using the project frame
    /// rate for timeline duration.
    pub fn to_asset(
        &self,
        id: AssetId,
        name: impl Into<String>,
        path: impl Into<PathBuf>,
        project_frame_rate: FrameRate,
    ) -> Result<MediaAsset, MediaError> {
        let mut asset = MediaAsset::new(id, name, path, self.kind)?;
        if let Some(seconds) = self.duration_seconds {
            asset = asset.with_duration(Frame::from_seconds(seconds, project_frame_rate));
        }
        if let Some(resolution) = self.resolution {
            asset = asset.with_resolution(resolution);
        }
        if let Some(audio) = self.audio {
            asset = asset.with_audio(audio);
        }
        if let Some(frame_rate) = self.frame_rate {
            asset = asset.with_source_frame_rate(frame_rate);
        }
        Ok(asset)
    }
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

    /// Iterates over assets mutably in insertion order.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut MediaAsset> {
        self.assets.iter_mut()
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
    fn empty_names_are_rejected() {
        let error = MediaAsset::new(AssetId::new(), "  ", "media/file.mp4", MediaKind::Video)
            .expect_err("empty name");
        assert!(matches!(error, MediaError::InvalidName));
    }

    #[test]
    fn optional_asset_fields_deserialize_when_missing() {
        let id = AssetId::new();
        let json =
            format!(r#"{{"id":"{id}","name":"clip","path":"media/clip.mp4","kind":"video"}}"#);
        let asset: MediaAsset = serde_json::from_str(&json).expect("deserialize asset");
        assert_eq!(asset.id(), id);
        assert!(asset.duration().is_none());
        assert!(asset.resolution().is_none());
        assert!(asset.audio().is_none());
        assert!(asset.source_frame_rate().is_none());
    }

    #[test]
    fn probed_metadata_builds_an_asset() {
        let info = MediaInfo {
            kind: MediaKind::Video,
            duration: Some(Frame::new(300)),
            duration_seconds: Some(10.0),
            frame_rate: Some(FrameRate::fps_30()),
            resolution: Some(Resolution::hd_1080p()),
            audio: Some(AudioProperties::new(SampleRate::hz_48k(), 2).expect("audio")),
            video_codec: Some("h264".to_owned()),
            audio_codec: Some("aac".to_owned()),
        };
        let asset = info
            .to_asset(
                AssetId::new(),
                "clip",
                "media/clip.mp4",
                FrameRate::fps_30(),
            )
            .expect("asset");
        assert_eq!(asset.duration(), Some(Frame::new(300)));
        assert_eq!(asset.source_frame_rate(), Some(FrameRate::fps_30()));
        assert_eq!(asset.audio().map(AudioProperties::channels), Some(2));
    }
}
