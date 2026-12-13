//! Project document model, settings, and persistence.
//!
//! A project is a self-contained document: settings, media library, and
//! timeline. The on-disk format is versioned JSON so external tools and the
//! future MCP bridge can inspect and modify projects without a UI.

#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;

use beacon_core::{FrameRate, Resolution, SampleRate};
use beacon_media::{MediaAsset, MediaError, MediaLibrary};
use beacon_timeline::{Timeline, TimelineError, TrackKind};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current project file schema version.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Errors produced while creating, validating, or persisting projects.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// A project name must not be empty.
    #[error("project name must not be empty")]
    InvalidName,
    /// A project file uses an unsupported schema version.
    #[error("unsupported project schema version {found}; this build supports up to {supported}")]
    UnsupportedSchemaVersion {
        /// Version found in the file.
        found: u32,
        /// Highest version supported by this build.
        supported: u32,
    },
    /// JSON serialization or deserialization failed.
    #[error("project JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// A filesystem operation failed.
    #[error("project I/O error for {path}: {source}")]
    Io {
        /// Path that failed.
        path: std::path::PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// Timeline validation failed.
    #[error(transparent)]
    Timeline(#[from] TimelineError),
    /// Media library validation failed.
    #[error(transparent)]
    Media(#[from] MediaError),
    /// Settings validation failed.
    #[error("invalid project settings: {0}")]
    Settings(String),
}

/// Format and timing settings shared by every track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSettings {
    frame_rate: FrameRate,
    resolution: Resolution,
    sample_rate: SampleRate,
}

impl ProjectSettings {
    /// Creates project settings.
    #[must_use]
    pub const fn new(
        frame_rate: FrameRate,
        resolution: Resolution,
        sample_rate: SampleRate,
    ) -> Self {
        Self {
            frame_rate,
            resolution,
            sample_rate,
        }
    }

    /// Returns the project frame rate.
    #[must_use]
    pub const fn frame_rate(self) -> FrameRate {
        self.frame_rate
    }

    /// Returns the project resolution.
    #[must_use]
    pub const fn resolution(self) -> Resolution {
        self.resolution
    }

    /// Returns the project audio sample rate.
    #[must_use]
    pub const fn sample_rate(self) -> SampleRate {
        self.sample_rate
    }

    /// Validates settings.
    pub fn validate(self) -> Result<(), ProjectError> {
        if self.resolution.width() == 0 || self.resolution.height() == 0 {
            return Err(ProjectError::Settings(
                "resolution must be non-zero".to_owned(),
            ));
        }
        Ok(())
    }
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            frame_rate: FrameRate::fps_30(),
            resolution: Resolution::hd_1080p(),
            sample_rate: SampleRate::hz_48k(),
        }
    }
}

/// A Beacon project document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    schema_version: u32,
    name: String,
    settings: ProjectSettings,
    timeline: Timeline,
    media: MediaLibrary,
}

impl Project {
    /// Creates a project with one video track and one audio track.
    pub fn new(name: impl Into<String>, settings: ProjectSettings) -> Result<Self, ProjectError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        settings.validate()?;
        let mut timeline = Timeline::new();
        timeline.add_track("Video 1", TrackKind::Video)?;
        timeline.add_track("Audio 1", TrackKind::Audio)?;
        Ok(Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            name,
            settings,
            timeline,
            media: MediaLibrary::new(),
        })
    }

    /// Creates a project with an empty timeline.
    pub fn empty(name: impl Into<String>, settings: ProjectSettings) -> Result<Self, ProjectError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        settings.validate()?;
        Ok(Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            name,
            settings,
            timeline: Timeline::new(),
            media: MediaLibrary::new(),
        })
    }

    /// Returns the project name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the project settings.
    #[must_use]
    pub const fn settings(&self) -> ProjectSettings {
        self.settings
    }

    /// Returns the project timeline.
    #[must_use]
    pub const fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Returns the project media library.
    #[must_use]
    pub const fn media(&self) -> &MediaLibrary {
        &self.media
    }

    /// Returns the media library mutably for import/remove operations.
    pub fn media_mut(&mut self) -> &mut MediaLibrary {
        &mut self.media
    }

    /// Returns the timeline mutably for editing operations.
    pub fn timeline_mut(&mut self) -> &mut Timeline {
        &mut self.timeline
    }

    /// Renames the project.
    pub fn rename(&mut self, name: impl Into<String>) -> Result<(), ProjectError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        self.name = name;
        Ok(())
    }

    /// Replaces project settings.
    pub fn set_settings(&mut self, settings: ProjectSettings) -> Result<(), ProjectError> {
        settings.validate()?;
        self.settings = settings;
        Ok(())
    }

    /// Adds a media asset to the project library.
    pub fn add_asset(&mut self, asset: MediaAsset) -> Result<(), ProjectError> {
        self.media.add(asset)?;
        Ok(())
    }

    /// Removes a media asset from the project library.
    pub fn remove_asset(&mut self, id: beacon_core::AssetId) -> Result<MediaAsset, ProjectError> {
        Ok(self.media.remove(id)?)
    }

    /// Validates the project's structural invariants.
    pub fn validate(&self) -> Result<(), ProjectError> {
        if self.name.trim().is_empty() {
            return Err(ProjectError::InvalidName);
        }
        if self.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchemaVersion {
                found: self.schema_version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        self.settings.validate()?;
        self.timeline.validate()?;
        Ok(())
    }

    /// Serializes the project to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, ProjectError> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Deserializes and validates a project from JSON.
    pub fn from_json(json: &str) -> Result<Self, ProjectError> {
        let project: Self = serde_json::from_str(json)?;
        if project.schema_version > CURRENT_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchemaVersion {
                found: project.schema_version,
                supported: CURRENT_SCHEMA_VERSION,
            });
        }
        project.validate()?;
        Ok(project)
    }

    /// Saves the project to a JSON file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| ProjectError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let json = self.to_json()?;
        fs::write(path, json).map_err(|source| ProjectError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Loads a project from a JSON file.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let path = path.as_ref();
        let json = fs::read_to_string(path).map_err(|source| ProjectError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_json(&json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::{AssetId, Frame, TimeRange};
    use beacon_media::MediaKind;
    use beacon_timeline::Clip;

    fn project() -> Project {
        Project::new("Test Project", ProjectSettings::default()).expect("project")
    }

    #[test]
    fn new_project_has_default_tracks() {
        let project = project();
        assert_eq!(project.timeline().tracks().len(), 2);
        assert_eq!(project.timeline().tracks()[0].kind(), TrackKind::Video);
        assert_eq!(project.timeline().tracks()[1].kind(), TrackKind::Audio);
    }

    #[test]
    fn json_round_trip_preserves_document() {
        let mut project = project();
        let asset = MediaAsset::new(
            AssetId::new(),
            "sample.mp4",
            "media/sample.mp4",
            MediaKind::Video,
        )
        .expect("asset")
        .with_duration(Frame::new(300));
        project.add_asset(asset).expect("asset");
        let track = project.timeline().tracks()[0].id();
        let clip = Clip::new(
            project.media().iter().next().expect("asset").id(),
            "clip",
            TimeRange::new(Frame::ZERO, Frame::new(120)),
            Frame::ZERO,
        )
        .expect("clip");
        project.timeline_mut().add_clip(track, clip).expect("clip");
        let json = project.to_json().expect("serialize");
        let decoded = Project::from_json(&json).expect("deserialize");
        assert_eq!(project, decoded);
    }

    #[test]
    fn unsupported_schema_versions_are_rejected() {
        let json = r#"{
            "schema_version": 999,
            "name": "future",
            "settings": {
                "frame_rate": {"numerator": 30, "denominator": 1},
                "resolution": {"width": 1920, "height": 1080},
                "sample_rate": 48000
            },
            "timeline": {"tracks": []},
            "media": {"assets": []}
        }"#;
        assert!(matches!(
            Project::from_json(json),
            Err(ProjectError::UnsupportedSchemaVersion { found: 999, .. })
        ));
    }

    #[test]
    fn empty_names_are_rejected() {
        assert!(matches!(
            Project::new("  ", ProjectSettings::default()),
            Err(ProjectError::InvalidName)
        ));
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("beacon-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("project.json");
        let project = project();
        project.save(&path).expect("save");
        let loaded = Project::load(&path).expect("load");
        assert_eq!(project, loaded);
        let _ = fs::remove_dir_all(dir);
    }
}
